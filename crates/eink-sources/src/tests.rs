//! Alle Abrufe laufen gegen einen Server auf diesem Rechner.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use eink_core::{EventTime, FetchError, Fetcher, HassConfig, SourceData, SourceKey, Store};
use jiff::Timestamp;

use crate::http::{origin, user_url};
use crate::{json_path, value_text, HttpFetcher, PlaceSearch, Timeouts};

#[derive(Clone)]
pub(crate) enum Reply {
    /// Status, zusätzliche Kopfzeilen, Inhalt mit Längenangabe.
    Full(u16, &'static str, Vec<u8>),
    /// Ohne Längenangabe, Ende durch Schließen.
    Unsized(Vec<u8>),
    /// Kündigt mehr an, als kommt.
    Cut(Vec<u8>),
    /// Schickt den Inhalt in Stücken über die angegebene Zeit.
    Slow(Vec<u8>, Duration),
    Silent,
}

pub(crate) struct Server {
    pub(crate) url: String,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub(crate) fn new(route: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let record = seen.clone();
        let route = Arc::new(route);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (record, route) = (record.clone(), route.clone());
                std::thread::spawn(move || serve(stream, &record, &*route));
            }
        });
        Server { url, seen }
    }

    fn fixed(reply: Reply) -> Server {
        Server::new(move |_| reply.clone())
    }

    fn ok(body: &str) -> Server {
        Server::fixed(Reply::Full(200, "", body.as_bytes().to_vec()))
    }

    pub(crate) fn requests(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

fn serve(stream: TcpStream, seen: &Mutex<Vec<String>>, route: &dyn Fn(&str) -> Reply) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut head = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        if line == "\r\n" {
            break;
        }
        head.push_str(&line);
    }
    let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
    seen.lock().unwrap().push(head);
    let mut out = stream;
    let header = |status: u16, extra: &str, length: Option<usize>| {
        let length = length.map_or(String::new(), |n| format!("Content-Length: {n}\r\n"));
        format!("HTTP/1.1 {status} X\r\nConnection: close\r\n{length}{extra}\r\n")
    };
    let _ = match route(&path) {
        Reply::Full(status, extra, body) => out
            .write_all(header(status, extra, Some(body.len())).as_bytes())
            .and_then(|()| out.write_all(&body)),
        Reply::Unsized(body) => out
            .write_all(header(200, "", None).as_bytes())
            .and_then(|()| out.write_all(&body)),
        Reply::Cut(body) => out
            .write_all(header(200, "", Some(body.len() + 1000)).as_bytes())
            .and_then(|()| out.write_all(&body)),
        Reply::Slow(body, over) => {
            let _ = out.write_all(header(200, "", Some(body.len())).as_bytes());
            let pieces = 20;
            body.chunks(body.len().div_ceil(pieces)).try_for_each(|c| {
                std::thread::sleep(over / pieces as u32);
                out.write_all(c)
            })
        }
        Reply::Silent => {
            std::thread::sleep(Duration::from_secs(5));
            Ok(())
        }
    };
}

pub(crate) struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn store() -> (Dir, Store) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "eink-sources-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let store = Store::open(&dir).unwrap();
    (Dir(dir), store)
}

pub(crate) fn fetcher() -> (Dir, HttpFetcher) {
    let (dir, store) = store();
    (dir, HttpFetcher::new(store))
}

fn quick() -> Timeouts {
    let t = Duration::from_millis(700);
    Timeouts {
        resolve: t,
        connect: t,
        response: t,
        total_calendar: t,
        total_web: t,
        total_lan: t,
    }
}

pub(crate) fn now() -> Timestamp {
    "2026-12-25T10:00:00Z".parse().unwrap()
}

pub(crate) fn calendar(url: impl Into<String>) -> SourceKey {
    SourceKey::Calendar { url: url.into() }
}

fn news(url: impl Into<String>) -> SourceKey {
    SourceKey::News { url: url.into() }
}

pub(crate) const ICS: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:a\r\n\
DTSTART:20261226T180000Z\r\nDTEND:20261226T190000Z\r\nSUMMARY:Elternabend\r\n\
END:VEVENT\r\nEND:VCALENDAR\r\n";

/// Etwa 440 KB, wie der Kalender vom Bestandsgerät.
fn big_calendar() -> Vec<u8> {
    let mut ics = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n");
    let filler = "x".repeat(300);
    let mut i = 0;
    while ics.len() < 440_000 {
        ics.push_str(&format!(
            "BEGIN:VEVENT\r\nUID:{i}\r\nDTSTART:20270105T180000Z\r\nSUMMARY:Termin {i}\r\n\
             DESCRIPTION:{filler}\r\nEND:VEVENT\r\n"
        ));
        i += 1;
    }
    ics.push_str("END:VCALENDAR\r\n");
    ics.into_bytes()
}

fn events_of(data: SourceData) -> Vec<eink_core::Event> {
    match data {
        SourceData::Calendar(events) => events,
        other => panic!("{other:?}"),
    }
}

#[test]
fn calendar_ok() {
    let server = Server::ok(ICS);
    let (_d, mut f) = fetcher();
    let events = events_of(f.fetch(&calendar(&server.url), now()).unwrap());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].title, "Elternabend");
    assert!(matches!(events[0].when, EventTime::Timed { .. }));
}

/// Länger als die 10 s, an denen die alte Version scheiterte.
#[test]
fn slow_large_calendar_arrives_with_default_limits() {
    let server = Server::fixed(Reply::Slow(big_calendar(), Duration::from_secs(12)));
    let (_d, mut f) = fetcher();
    let started = Instant::now();
    let events = events_of(f.fetch(&calendar(&server.url), now()).unwrap());
    assert!(started.elapsed() >= Duration::from_secs(11));
    assert!(events.len() > 1000);
}

#[test]
fn errors_are_distinct_and_never_an_empty_calendar() {
    let (_d, mut f) = fetcher();
    f = f.with_timeouts(quick());
    let mut run = |reply: Reply| {
        let server = Server::fixed(reply);
        f.fetch(&calendar(&server.url), now())
    };
    let full = |status, body: &str| Reply::Full(status, "", body.as_bytes().to_vec());
    assert_eq!(run(full(404, "")), Err(FetchError::Http(404)));
    assert_eq!(run(full(500, ICS)), Err(FetchError::Http(500)));
    assert_eq!(run(full(401, "")), Err(FetchError::Unauthorized));
    assert_eq!(run(full(403, "")), Err(FetchError::Unauthorized));
    assert_eq!(
        run(full(200, "<html>Anmelden</html>")),
        Err(FetchError::Invalid)
    );
    assert_eq!(run(full(200, "")), Err(FetchError::Invalid));
    assert_eq!(run(Reply::Silent), Err(FetchError::Offline));
    assert_eq!(
        run(Reply::Slow(big_calendar(), Duration::from_secs(3))),
        Err(FetchError::Offline)
    );
    assert_eq!(run(Reply::Cut(ICS.into())), Err(FetchError::Offline));
    let half = ICS.split("END:VEVENT").next().unwrap();
    assert_eq!(run(Reply::Unsized(half.into())), Err(FetchError::Offline));
    assert_eq!(events_of(run(Reply::Unsized(ICS.into())).unwrap()).len(), 1);
    assert_eq!(
        run(Reply::Full(200, "", vec![b'x'; (4 << 20) + 1])),
        Err(FetchError::TooLarge)
    );
    assert_eq!(
        run(Reply::Unsized(vec![b'x'; (4 << 20) + 1])),
        Err(FetchError::TooLarge)
    );
    // Nichts lauscht auf diesem Port.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    assert_eq!(
        f.fetch(&calendar(format!("http://{port}/")), now()),
        Err(FetchError::Offline)
    );
}

#[test]
fn only_http_https_and_webcal() {
    assert_eq!(
        user_url(" webcal://example.org/a b.ics#x ").unwrap(),
        "https://example.org/a%20b.ics"
    );
    assert_eq!(
        user_url("WEBCALS://example.org/").unwrap(),
        "https://example.org/"
    );
    assert_eq!(
        user_url("HTTP://example.org").unwrap(),
        "http://example.org"
    );
    assert_eq!(user_url(""), Err(FetchError::NotConfigured));
    for bad in [
        "file:///etc/passwd",
        "ftp://x/y",
        "example.org/a",
        "https:///a",
    ] {
        assert_eq!(user_url(bad), Err(FetchError::Invalid), "{bad}");
    }
    assert_eq!(
        origin("https://u:geheim@example.org:8443/pfad/geheim?t=geheim"),
        "https://example.org:8443"
    );
}

#[test]
fn redirects_are_limited_and_stay_http() {
    let server = Server::new(|path| match path {
        "/a" => Reply::Full(302, "Location: /b\r\n", Vec::new()),
        "/b" => Reply::Full(200, "", ICS.into()),
        "/loop" => Reply::Full(302, "Location: /loop\r\n", Vec::new()),
        _ => Reply::Full(302, "Location: file:///etc/passwd\r\n", Vec::new()),
    });
    let (_d, mut f) = fetcher();
    let ok = f.fetch(&calendar(format!("{}/a", server.url)), now());
    assert_eq!(events_of(ok.unwrap()).len(), 1);
    let looped = f.fetch(&calendar(format!("{}/loop", server.url)), now());
    assert_eq!(looped, Err(FetchError::Invalid));
    assert!(server.requests().len() <= 9);
    assert!(f
        .fetch(&calendar(format!("{}/file", server.url)), now())
        .is_err());
}

const OPEN_METEO: &str = r#"{
 "current": {"temperature_2m": 19.0, "weather_code": 1, "apparent_temperature": 18.2,
             "relative_humidity_2m": 60, "wind_speed_10m": 11.5},
 "daily": {
  "time": ["2026-07-15","2026-07-16","2026-07-17","2026-07-18","2026-07-19","2026-07-20","2026-07-21"],
  "weather_code": [2,3,61,0,45,80,65],
  "temperature_2m_max": [22.1,20.4,18.9,24.0,19.5,17.2,21.8],
  "temperature_2m_min": [12.3,11.8,10.5,13.1,9.9,8.7,12.0],
  "sunrise": ["2026-07-15T05:12","2026-07-16T05:13","2026-07-17T05:14","2026-07-18T05:16","2026-07-19T05:17","2026-07-20T05:18","2026-07-21T05:19"],
  "sunset": ["2026-07-15T21:24","2026-07-16T21:23","2026-07-17T21:22","2026-07-18T21:20","2026-07-19T21:19","2026-07-20T21:18","2026-07-21T21:16"],
  "precipitation_sum": [0,0,3.5,0,0,1.2,null]
 },
 "hourly": {"time": ["2026-07-15T00:00","2026-07-15T01:00","2026-07-15T02:00"],
  "temperature_2m": [13.0,12.5,null], "weather_code": [1,2,3], "precipitation": [0,0.4,0]}
}"#;

#[test]
fn weather_seven_days() {
    let server = Server::ok(OPEN_METEO);
    let (_d, f) = fetcher();
    let mut f = f.with_weather_url(format!("{}/v1/forecast", server.url));
    let key = SourceKey::weather(52.375, 9.732).unwrap();
    let SourceData::Weather(w) = f.fetch(&key, now()).unwrap() else {
        panic!()
    };
    assert_eq!((w.temp, w.code, w.humidity), (19.0, 1, Some(60.0)));
    assert_eq!(w.daily.len(), 7);
    assert_eq!(w.daily[0].date.to_string(), "2026-07-15");
    assert_eq!(w.daily[6].rain_mm, None);
    assert_eq!(w.hourly.len(), 2);
    assert_eq!(w.sunrise.unwrap().to_string(), "2026-07-15T05:12:00");
    let request = &server.requests()[0];
    assert!(
        request.contains("latitude=52.3750&longitude=9.7320"),
        "{request}"
    );
    assert!(request.contains("forecast_days=7") && request.contains("timezone=auto"));
}

#[test]
fn weather_broken_and_unconfigured() {
    let server = Server::ok(r#"{"error":true}"#);
    let (_d, f) = fetcher();
    let mut f = f.with_weather_url(server.url.clone());
    let key = SourceKey::weather(0.0, 0.0).unwrap();
    assert_eq!(f.fetch(&key, now()), Err(FetchError::Invalid));
    let bad = SourceKey::Weather {
        lat: "1&x=2".into(),
        lon: "0".into(),
    };
    assert_eq!(f.fetch(&bad, now()), Err(FetchError::NotConfigured));
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn rss_atom_and_rdf() {
    let rss = r#"<?xml version="1.0" encoding="ISO-8859-1"?><rss version="2.0"><channel>
<title>Kanal</title><image><title>Logo</title></image>
<item><media:title>nein</media:title><title><![CDATA[Stra&szlig;e & <b>Br\u00fccke</b>]]></title>
<description>&lt;p&gt;Erster   Absatz&lt;/p&gt;</description>
<pubDate>Thu, 24 Dec 2026 09:30:00 CET</pubDate></item>
<item><title>Zwei</title><source><title>fremd</title></source></item></channel></rss>"#;
    // Latin-1 als Bytes: ein „ü“ ist ein Byte.
    let bytes: Vec<u8> = rss
        .replace("\\u00fc", "ü")
        .chars()
        .map(|c| c as u8)
        .collect();
    let server = Server::fixed(Reply::Full(200, "", bytes));
    let (_d, mut f) = fetcher();
    let SourceData::News(items) = f.fetch(&news(&server.url), now()).unwrap() else {
        panic!()
    };
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].title, "Straße & Brücke");
    assert_eq!(items[0].summary, "Erster Absatz");
    assert_eq!(
        items[0].published.unwrap().to_string(),
        "2026-12-24T08:30:00Z"
    );
    assert_eq!(items[1].title, "Zwei");

    let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>f</title>
<entry><title type="html">Eins &amp;amp; zwei</title><updated>2026-12-24T10:00:00+01:00</updated>
<content type="xhtml"><div><p>Lang</p></div></content><summary>Kurz</summary></entry></feed>"#;
    let items = crate::news::parse(atom.as_bytes()).unwrap();
    assert_eq!(items[0].title, "Eins & zwei");
    assert_eq!(items[0].summary, "Kurz");
    assert!(items[0].published.is_some());

    let rdf = r#"<rdf:RDF><channel/><item rdf:about="x"><title>R</title>
<dc:date>2026-12-24T10:00:00Z</dc:date></item></rdf:RDF>"#;
    assert_eq!(crate::news::parse(rdf.as_bytes()).unwrap()[0].title, "R");

    assert_eq!(
        crate::news::parse(b"<rss><channel></channel></rss>"),
        Ok(vec![])
    );
    for broken in [
        "",
        "<html></html>",
        "Fehler",
        "<rss><channel><item><title>x",
        "<rss a=\"",
    ] {
        assert_eq!(
            crate::news::parse(broken.as_bytes()),
            Err(FetchError::Invalid),
            "{broken}"
        );
    }
}

#[test]
fn json_sources() {
    let server = Server::new(|path| {
        let body = match path {
            "/json" => r#"{"data":{"werte":[{"t":21.5}]}}"#,
            "/text" => "21.5 Grad",
            _ => r#"{"data": "#,
        };
        Reply::Full(200, "", body.into())
    });
    let (_d, mut f) = fetcher();
    let mut get = |p: &str| {
        f.fetch(
            &SourceKey::Json {
                url: format!("{}{p}", server.url),
            },
            now(),
        )
    };
    let SourceData::Json(v) = get("/json").unwrap() else {
        panic!()
    };
    assert_eq!(value_text(json_path(&v, "data.werte.0.t").unwrap()), "21.5");
    assert_eq!(json_path(&v, "data.werte.9"), None);
    assert_eq!(json_path(&v, "fehlt"), None);
    assert_eq!(get("/text"), Ok(SourceData::Json("21.5 Grad".into())));
    assert_eq!(get("/kaputt"), Err(FetchError::Invalid));
}

const TOKEN: &str = "sentinel-token-7f3a";

fn hass_fetcher(base_url: &str) -> (Dir, HttpFetcher) {
    let (dir, store) = store();
    store
        .set_hass(&HassConfig {
            base_url: base_url.into(),
            token: TOKEN.into(),
        })
        .unwrap();
    (dir, HttpFetcher::new(store).with_timeouts(quick()))
}

fn entity(name: &str) -> SourceKey {
    SourceKey::Hass {
        entity: name.into(),
    }
}

#[test]
fn hass_states() {
    let server = Server::new(|path| {
        match path {
        "/api/states/sensor.wohnzimmer" => Reply::Full(
            200,
            "",
            r#"{"entity_id":"sensor.wohnzimmer","state":"21.5","attributes":{"unit_of_measurement":"°C","friendly_name":"Wohnzimmer"}}"#.into(),
        ),
        "/api/states/sensor.a%20b%2F..%3Fx" => Reply::Full(200, "", r#"{"state":"on"}"#.into()),
        "/api/states/sensor.weg" => Reply::Full(404, "", Vec::new()),
        "/api/states/sensor.kaputt" => Reply::Full(200, "", "nein".into()),
        "/api/states/sensor.gross" => Reply::Full(200, "", vec![b' '; (1 << 20) + 1]),
        "/api/states/sensor.still" => Reply::Silent,
        _ => Reply::Full(500, "", Vec::new()),
    }
    });
    let (_d, mut f) = hass_fetcher(&format!("{}/", server.url));
    let SourceData::Hass(s) = f.fetch(&entity("sensor.wohnzimmer"), now()).unwrap() else {
        panic!()
    };
    assert_eq!(
        (s.state.as_str(), s.unit.as_str(), s.name.as_str()),
        ("21.5", "°C", "Wohnzimmer")
    );
    let request = server.requests()[0].clone();
    assert!(request.contains(&format!("Bearer {TOKEN}")));
    assert!(!request.lines().next().unwrap().contains(TOKEN));
    assert!(f.fetch(&entity("sensor.a b/..?x"), now()).is_ok());
    let mut error = |name: &str| f.fetch(&entity(name), now()).unwrap_err();
    assert_eq!(error("sensor.weg"), FetchError::Http(404));
    assert_eq!(error("sensor.kaputt"), FetchError::Invalid);
    assert_eq!(error("sensor.gross"), FetchError::TooLarge);
    assert_eq!(error("sensor.still"), FetchError::Offline);
    assert_eq!(error("sensor.anders"), FetchError::Http(500));
    assert_eq!(error(".."), FetchError::NotConfigured);
}

#[test]
fn hass_never_follows_redirects() {
    let other = Server::ok(r#"{"state":"gestohlen"}"#);
    let location: &'static str =
        Box::leak(format!("Location: {}/x\r\n", other.url).into_boxed_str());
    let server = Server::fixed(Reply::Full(302, location, Vec::new()));
    let (_d, mut f) = hass_fetcher(&server.url);
    assert_eq!(
        f.fetch(&entity("sensor.x"), now()),
        Err(FetchError::Http(302))
    );
    assert!(other.requests().is_empty());
}

#[test]
fn hass_not_configured() {
    let (_d, mut f) = fetcher();
    assert_eq!(
        f.fetch(&entity("sensor.x"), now()),
        Err(FetchError::NotConfigured)
    );
}

#[test]
fn system_values() {
    let (dir, _store) = store();
    let root = dir.0.join("root");
    for (path, text) in [
        ("proc/loadavg", "0.50 0.25 0.10 1/80 999"),
        (
            "proc/meminfo",
            "MemTotal:  437248 kB\nMemAvailable: 224256 kB\n",
        ),
        ("proc/uptime", "3600.5 100.0"),
        ("proc/sys/kernel/hostname", "rahmen\n"),
        ("sys/class/thermal/thermal_zone0/temp", "41850\n"),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let info = crate::system::read(&root);
    assert_eq!(info.load, [0.5, 0.25, 0.1]);
    assert_eq!((info.mem_total_mb, info.mem_used_mb), (427, 208));
    assert_eq!((info.uptime_s, info.hostname.as_str()), (3600, "rahmen"));
    assert_eq!(info.temp_c, Some(41.85));
    let empty = crate::system::read(&dir.0.join("leer"));
    assert_eq!((empty.mem_total_mb, empty.temp_c), (0, None));
}

const HITS: &str = r#"[
 {"display_name":"Hannover, Region Hannover, Niedersachsen, Deutschland","lat":"52.37","lon":"9.73",
  "name":"Hannover","addresstype":"city","type":"administrative",
  "address":{"city":"Hannover","state":"Niedersachsen","country":"Deutschland","country_code":"de","ISO3166-2-lvl4":"DE-NI"}},
 {"display_name":"30159, Hannover, Niedersachsen, Deutschland","lat":"52.37","lon":"9.74",
  "addresstype":"postcode",
  "address":{"postcode":"30159","city":"Hannover","state":"Niedersachsen","country":"Deutschland"}}
]"#;

fn places(url: &str) -> (PlaceSearch, Arc<AtomicU64>) {
    let clock = Arc::new(AtomicU64::new(0));
    let (start, ms) = (Instant::now(), clock.clone());
    let search = PlaceSearch::new()
        .with_url(format!("{url}/search"))
        .with_clock(Arc::new(move || {
            start + Duration::from_millis(ms.load(Ordering::SeqCst))
        }));
    (search, clock)
}

#[test]
fn places_labels_cache_and_rate_limit() {
    let server = Server::ok(HITS);
    let (search, clock) = places(&server.url);
    assert!(search.search("   ", "").is_empty());
    let hits = search.search("Hannover Mitte", "");
    assert_eq!(hits[0]["label"], "Hannover, Niedersachsen, Deutschland");
    assert_eq!(hits[0]["lat"], "52.37");
    assert_eq!((&hits[0]["country_code"], &hits[0]["state_code"]), (&"de".into(), &"DE-NI".into()));
    assert_eq!(hits[0]["type"], "city");
    assert_eq!(
        hits[1]["label"],
        "30159, Hannover, Niedersachsen, Deutschland"
    );
    assert_eq!(hits[1]["name"], "30159");
    let request = server.requests()[0].clone();
    for part in [
        "addressdetails=1",
        "limit=10",
        "accept-language=de",
        "q=Hannover%20Mitte",
    ] {
        assert!(request.contains(part), "{request}");
    }
    assert!(request
        .to_lowercase()
        .contains("user-agent: eink-display/"));

    // Gleiche Suche in anderer Schreibweise kommt aus dem Speicher.
    assert_eq!(search.search("  hannover   MITTE ", ""), hits);
    assert!(search.search("Berlin", "").is_empty());
    assert_eq!(server.requests().len(), 1);
    clock.store(1000, Ordering::SeqCst);
    assert_eq!(search.search("Berlin", "").len(), 2);
    clock.store(12 * 3_600_000 + 2000, Ordering::SeqCst);
    search.search("Hannover Mitte", "");
    assert_eq!(server.requests().len(), 3);
}

#[test]
fn postal_codes_are_looked_up_near_the_frame_first() {
    let server = Server::ok(HITS);
    let (search, clock) = places(&server.url);
    for (query, zone, want) in [
        ("30159", "Europe/Berlin", "&countrycodes=de,at,ch,li"),
        ("1010", "", "&countrycodes=de,at,ch,li"),
        ("10001", "America/New_York", "&countrycodes=us,ca"),
        ("SW1A 1AA", "Europe/London", "&countrycodes=gb"),
        ("100-0001", "Asia/Tokyo", ""),
        ("Hannover", "Europe/Berlin", ""),
    ] {
        clock.fetch_add(1000, Ordering::SeqCst);
        assert_eq!(search.search(query, zone).len(), 2);
        let request = server.requests().last().unwrap().clone();
        assert_eq!(request.contains("countrycodes"), !want.is_empty(), "{request}");
        assert!(request.contains(want), "{request}");
    }
    // Zu schnell gefragt heißt nicht „gibt es hier nicht“.
    let before = server.requests().len();
    assert!(search.search("80331", "Europe/Berlin").is_empty());
    assert_eq!(server.requests().len(), before);

    // Hier unbekannt: noch einmal überall.
    let none = Server::ok("[]");
    let search = PlaceSearch::new().with_url(format!("{}/search", none.url));
    assert!(search.search("99999", "Europe/Berlin").is_empty());
    let asked = none.requests();
    assert!(asked.len() == 2 && asked[0].contains("countrycodes") && !asked[1].contains("countrycodes"));
}

#[test]
fn places_cache_is_bounded() {
    let server = Server::ok("[]");
    let (search, clock) = places(&server.url);
    for i in 0..130 {
        clock.fetch_add(1000, Ordering::SeqCst);
        search.search(&format!("Ort {i}"), "Asia/Tokyo");
    }
    clock.fetch_add(1000, Ordering::SeqCst);
    search.search("Ort 129", "Asia/Tokyo");
    assert_eq!(server.requests().len(), 130);
    search.search("Ort 0", "Asia/Tokyo");
    assert_eq!(server.requests().len(), 131);
}

#[test]
fn places_fail_open() {
    for reply in [
        Reply::Full(500, "", Vec::new()),
        Reply::Full(200, "", "kaputt".into()),
        Reply::Full(200, "", vec![b' '; (1 << 20) + 1]),
    ] {
        let server = Server::fixed(reply);
        assert!(places(&server.url).0.search("x", "").is_empty());
    }
}

static LOG: Mutex<Vec<(String, log::Level, String)>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }
    fn log(&self, r: &log::Record<'_>) {
        LOG.lock().unwrap_or_else(PoisonError::into_inner).push((
            r.target().to_string(),
            r.level(),
            r.args().to_string(),
        ));
    }
    fn flush(&self) {}
}

#[test]
fn no_secret_in_any_log_line() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let _ = log::set_logger(&Capture);
        // Auf Trace schreibt ureq ganze Pfade mit, das Programm läuft auf Info.
        log::set_max_level(log::LevelFilter::Debug);
    });
    let server = Server::new(|path| {
        if path.contains("moved") {
            Reply::Full(302, "Location: /gone?sig=SECRET-location\r\n", Vec::new())
        } else {
            Reply::Full(404, "", Vec::new())
        }
    });
    let host = server.url.trim_start_matches("http://");
    let (_d, mut f) = fetcher();
    for key in [
        calendar(format!(
            "http://user:SECRET-pw@{host}/SECRET-path.ics?key=SECRET-query"
        )),
        news(format!("{}/moved/SECRET-feed", server.url)),
        calendar("ftp://SECRET-host/x"),
        calendar("http://bad host]/SECRET-bad"),
    ] {
        assert!(f.fetch(&key, now()).is_err());
    }
    let (_d2, mut h) = hass_fetcher(&server.url);
    assert!(h.fetch(&entity("sensor.x"), now()).is_err());

    let log = LOG.lock().unwrap_or_else(PoisonError::into_inner);
    assert!(log.iter().any(|(t, l, m)| {
        t.starts_with("eink_sources")
            && *l == log::Level::Warn
            && m.contains(host)
            && m.contains("HTTP 404")
    }));
    for (target, level, message) in log.iter() {
        let visible = target.starts_with("eink_sources") || *level <= log::Level::Info;
        if visible {
            assert!(
                !message.contains("SECRET") && !message.contains(TOKEN),
                "{target}: {message}"
            );
        }
        assert!(!message.contains(TOKEN), "{target} {level}: {message}");
        assert!(
            !message.contains("SECRET-pw"),
            "{target} {level}: {message}"
        );
    }
}
