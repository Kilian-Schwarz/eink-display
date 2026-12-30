use std::sync::atomic::{AtomicUsize, Ordering};

use hyper::StatusCode;

use super::gegenstelle::*;
use super::*;

const S: Duration = Duration::from_secs(1);

fn hier() -> Vec<IpAddr> {
    vec![Ipv4Addr::LOCALHOST.into()]
}

/// Zählt, was ganz angekommen ist, und antwortet mit der Länge.
fn zaehler() -> (Dienst, Arc<AtomicUsize>) {
    let n = Arc::new(AtomicUsize::new(0));
    let m = n.clone();
    let d = dienst(move |q: Request<Koerper>| {
        let m = m.clone();
        async move {
            let antwort = |s: StatusCode, t: String| Response::builder().status(s).body(http_body_util::Full::new(Bytes::from(t))).unwrap();
            let pfad = q.uri().path().to_string();
            if pfad == "/api/shown.png" {
                let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x08\0\0\0\x08".to_vec();
                b.resize(300_000, 7);
                return Response::new(http_body_util::Full::new(b.into()));
            }
            if pfad == "/api/plan" {
                return antwort(StatusCode::UNAUTHORIZED, r#"{"code":"kennt_dich_nicht"}"#.into());
            }
            match q.into_body().collect().await {
                Ok(b) => {
                    m.fetch_add(1, Ordering::SeqCst);
                    antwort(StatusCode::OK, format!("{{\"n\":{}}}", b.to_bytes().len()))
                }
                Err(_) => antwort(StatusCode::BAD_REQUEST, "{}".into()),
            }
        }
    });
    (d, n)
}

fn rahmen(f: Fristen) -> Direkt {
    Direkt::mit(hier, |a| a.is_loopback(), f)
}

/// `SPUR=1`: alle Meldungen mit Zeit in Millisekunden.
fn spur() {
    struct Spur;
    impl log::Log for Spur {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, r: &log::Record) {
            static DA: OnceLock<Instant> = OnceLock::new();
            println!("{:>6} {} {}", DA.get_or_init(Instant::now).elapsed().as_millis(), r.target(), r.args());
        }
        fn flush(&self) {}
    }
    if std::env::var("SPUR").is_ok() {
        let _ = log::set_logger(&Spur);
        log::set_max_level(log::LevelFilter::Trace);
    }
}

/// Auf macOS bekommt `[::]:0` mitunter einen Anschluss, den ein anderes Programm
/// auf 127.0.0.1 schon hat, und alles geht an dieses. Der Rahmen hört dann
/// nichts und sagt es nicht. Nur dort gibt es darum einen neuen Versuch; Linux
/// vergibt keinen Anschluss doppelt.
async fn auf(d: &Direkt, sitzung: &str, dienst: Dienst) -> (Browser, Antwort) {
    spur();
    for _ in 0..if cfg!(target_os = "macos") { 3 } else { 1 } {
        let (mut b, a) = Browser::neu().await;
        let r = d.verbinden(a, sitzung.into(), dienst.clone()).await.unwrap();
        b.antwort(&r);
        if b.bis(10 * S, |b| b.offen).await {
            return (b, r);
        }
        drop(b);
        // Erst ohne Verbindung gibt der Rahmen den Anschluss her.
        let _ = tokio::time::timeout(30 * S, async { while d.laeuft() { tokio::time::sleep(S / 20).await } }).await;
    }
    panic!("nicht offen");
}

async fn ruhig(d: &Direkt) {
    for _ in 0..100 {
        if !d.laeuft() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("läuft noch");
}

#[tokio::test]
async fn questions_go_through_and_afterwards_nothing_runs() {
    let d = rahmen(Fristen::default());
    assert!(!d.laeuft());
    let (dienst, n) = zaehler();
    let aufgaben = tokio::runtime::Handle::current().metrics().num_alive_tasks();
    let (mut b, a) = auf(&d, "a", dienst).await;
    assert!(d.laeuft());
    let e = b.fragen("GET", "/api/status", None, &[]).await.unwrap();
    assert_eq!((e.status, e.json()["n"].as_u64()), (200, Some(0)));
    // Mehr, als ohne PLATZ ginge.
    let e = b.fragen("POST", "/api/photos", Some("multipart/form-data; boundary=x"), &vec![1; 700_001]).await.unwrap();
    assert_eq!(e.json()["n"].as_u64(), Some(700_001));
    assert_eq!(n.load(Ordering::SeqCst), 2);
    let e = b.fragen("GET", "/api/shown.png", None, &[]).await.unwrap();
    assert_eq!((e.inhalt.len(), e.kopf["t"].as_str(), e.kopf["l"].as_u64()), (300_000, Some("image/png"), Some(300_000)));

    let port = a.adressen[0].parse::<SocketAddr>().unwrap().port();
    assert!(std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).is_err() || cfg!(target_os = "macos"));
    // Eine kaputte Nachricht schließt; danach ist nichts mehr offen.
    b.roh(vec![9]);
    assert!(b.bis(5 * S, |b| b.zu).await, "der Browser erfährt es nicht");
    ruhig(&d).await;
    tokio::task::yield_now().await;
    assert_eq!(tokio::runtime::Handle::current().metrics().num_alive_tasks(), aufgaben);
    std::net::UdpSocket::bind((Ipv6Addr::UNSPECIFIED, port)).expect("Anschluss noch belegt");
    // Und wieder von vorn.
    let (dienst, _) = zaehler();
    auf(&d, "a", dienst).await;
}

#[tokio::test]
async fn rules_close_the_connection() {
    let kopf = |nr: u32, t: &str| {
        let mut m = vec![KOPF];
        m.extend(nr.to_be_bytes());
        m.extend(t.as_bytes());
        m
    };
    let get = r#"{"m":"GET","p":"/api/status"}"#;
    let post = r#"{"m":"POST","p":"/api/photos","t":"multipart/form-data; boundary=x","l":10}"#;
    let stueck = |nr: u32, n: usize| {
        let mut m = vec![STUECK];
        m.extend(nr.to_be_bytes());
        m.resize(5 + n, 0);
        m
    };
    let ende = |nr: u32| vec![ENDE, 0, 0, 0, nr as u8];
    let faelle: Vec<(&str, Vec<Vec<u8>>)> = vec![
        ("kurz", vec![vec![1, 0]]),
        ("Art", vec![kopf(1, post), vec![7, 0, 0, 0, 1]]),
        ("doppelt", vec![kopf(1, get), kopf(1, get)]),
        ("rückwärts", vec![kopf(5, get), kopf(4, get)]),
        ("Nummer 0", vec![kopf(0, get)]),
        ("fremde Nummer", vec![stueck(3, 5)]),
        ("kein JSON", vec![kopf(1, "{")]),
        ("fremdes Feld", vec![kopf(1, r#"{"m":"GET","p":"/api/status","h":{"host":"x"}}"#)]),
        ("Zeilenumbruch", vec![kopf(1, "{\"m\":\"GET\",\"p\":\"/api/status\\r\\nX: y\"}")]),
        ("fremde Adresse", vec![kopf(1, r#"{"m":"GET","p":"http://a.example/api/status"}"#)]),
        ("falscher Typ", vec![kopf(1, r#"{"m":"POST","p":"/api/photos","t":"text/html","l":10}"#)]),
        ("mehr als gesagt", vec![kopf(1, post), stueck(1, 11)]),
        ("weniger als gesagt", vec![kopf(1, post), stueck(1, 5), ende(1)]),
        ("Inhalt ohne Ansage", vec![kopf(1, get), stueck(1, 1)]),
        ("leeres Stück", vec![kopf(1, post), stueck(1, 0)]),
        ("zu großes Stück", vec![kopf(1, r#"{"m":"POST","p":"/api/photos","t":"multipart/form-data; boundary=x","l":90000}"#), stueck(1, GROSS + 1)]),
        ("neun zugleich", (1..=9).map(|n| kopf(n, post)).collect()),
        ("ohne Platz", {
            let mut v = vec![kopf(1, r#"{"m":"POST","p":"/api/photos/bulk","t":"application/json","l":262144}"#)];
            // Der Handler liest nie: siehe unten.
            v.extend((0..9).map(|_| stueck(1, GROSS)));
            v
        }),
    ];
    for (name, nachrichten) in faelle {
        let d = rahmen(Fristen::default());
        let wirkung = Arc::new(AtomicUsize::new(0));
        let w = wirkung.clone();
        let dienst = dienst(move |q: Request<Koerper>| {
            let w = w.clone();
            async move {
                if q.uri().path() == "/api/photos/bulk" {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
                if q.uri().path() == "/api/photos" && q.into_body().collect().await.is_ok() {
                    w.fetch_add(1, Ordering::SeqCst);
                }
                std::future::pending::<()>().await;
                Response::new(http_body_util::Empty::<Bytes>::new())
            }
        });
        let (mut b, _) = auf(&d, "a", dienst).await;
        nachrichten.into_iter().for_each(|m| b.roh(m));
        assert!(b.bis(5 * S, |b| b.zu).await, "{name}: bleibt offen");
        assert!(b.eingang.is_empty(), "{name}: {:?}", b.eingang);
        ruhig(&d).await;
        assert_eq!(wirkung.load(Ordering::SeqCst), 0, "{name}");
    }
}

#[tokio::test]
async fn refusals_say_no_more_than_a_code() {
    let d = rahmen(Fristen::default());
    let (dienst, n) = zaehler();
    let (mut b, _) = auf(&d, "a", dienst).await;
    for (m, p) in [("GET", "/leitung/stand"), ("POST", "/leitung/direkt"), ("GET", "/api/device/backup"), ("HEAD", "/api/status"), ("GET", "/image/%2e%2e"), ("GET", "//api/status")] {
        let e = b.fragen(m, p, None, &[]).await.unwrap();
        assert_eq!((e.status, e.json()["code"].as_str()), (403, Some("nur_zuhause")), "{m} {p}");
    }
    let nr = b.kopf("POST", "/api/show_now", Some("application/json"), 16 * 1024 + 1);
    let e = b.abholen(nr).await.unwrap();
    assert_eq!((e.status, e.json()["code"].as_str()), (413, Some("zu_gross")));
    // Der Rest einer abgelehnten Anfrage stört nicht.
    b.schicken(STUECK, nr, &[1; 100]);
    b.schicken(ENDE, nr, &[]);
    assert_eq!(n.load(Ordering::SeqCst), 0);
    // Die Sitzung ist weg: eine letzte Antwort, dann zu.
    let e = b.fragen("GET", "/api/plan", None, &[]).await.unwrap();
    assert_eq!((e.status, e.json()["code"].as_str()), (401, Some("kennt_dich_nicht")));
    assert!(b.bis(5 * S, |b| b.zu).await);
    ruhig(&d).await;
}

#[tokio::test]
async fn too_many_questions_are_slowed_down() {
    let d = rahmen(Fristen::default());
    let (dienst, n) = zaehler();
    let (mut b, _) = auf(&d, "a", dienst).await;
    let mut gebremst = 0;
    for _ in 0..700 {
        let e = b.fragen("GET", "/api/status", None, &[]).await.unwrap();
        gebremst += usize::from(e.status == 429);
    }
    assert!(gebremst > 50 && n.load(Ordering::SeqCst) >= 400, "{gebremst}");
}

#[tokio::test]
async fn deadlines_and_places() {
    let kurz = Fristen { oeffnen: 2 * S, still: 60 * S, gilt: 3 * S, ..Fristen::default() };
    let d = rahmen(kurz);
    let (dienst, _) = zaehler();
    // Niemand kommt.
    let (_b, a) = Browser::neu().await;
    d.verbinden(a.clone(), "x".into(), dienst.clone()).await.unwrap();
    tokio::time::sleep(5 * S).await;
    assert!(!d.laeuft(), "nicht geöffnet, aber noch da");
    // Nur die eigene Sitzung verlängert.
    let (mut b, r) = auf(&d, "a", dienst.clone()).await;
    let da = Instant::now();
    assert!(!d.weiter(&r.id, "b").await && !d.weiter("0123456789abcdef", "a").await);
    b.bis(2 * S, |b| b.zu).await;
    assert!(d.weiter(&r.id, "a").await);
    b.bis(10 * S, |b| b.zu).await;
    let gelebt = da.elapsed();
    assert!(b.zu && gelebt > 4 * S && gelebt < 9 * S, "{gelebt:?}");
    ruhig(&d).await;

    // Höchstens zwei je Sitzung, vier zusammen.
    let d = rahmen(Fristen::default());
    let (mut b1, _) = auf(&d, "a", dienst.clone()).await;
    let (_b2, _) = auf(&d, "a", dienst.clone()).await;
    let (_b3, r3) = auf(&d, "a", dienst.clone()).await;
    assert!(d.weiter(&r3.id, "a").await);
    let nr = b1.kopf("GET", "/api/status", None, 0);
    b1.schicken(ENDE, nr, &[]);
    assert!(!b1.bis(2 * S, |b| b.eingang.iter().any(|(art, ..)| *art == KOPF)).await, "die älteste hätte weichen müssen");
    for s in ["b", "c"] {
        d.verbinden(a.clone(), s.into(), dienst.clone()).await.unwrap();
    }
    assert_eq!(d.verbinden(a.clone(), "d".into(), dienst.clone()).await.err(), Some(Fehler::Voll));
}

/// Fremde Pakete, auch mit gültigem STUN ohne Kennwort: keine Antwort, kein Abriss.
#[tokio::test]
async fn noise_gets_no_answer() {
    let d = rahmen(Fristen::default());
    let (dienst, _) = zaehler();
    let (mut b, a) = auf(&d, "a", dienst).await;
    let ziel: SocketAddr = a.adressen[0].parse().unwrap();
    let fremd = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut stun = vec![0, 1, 0, 0, 0x21, 0x12, 0xa4, 0x42];
    stun.extend([5; 12]);
    let mut zufall = 1u32;
    for i in 0..20_000usize {
        let mut p: Vec<u8> = (0..i % 1400).map(|_| { zufall = zufall.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (zufall >> 24) as u8 }).collect();
        if i % 3 == 0 {
            p.splice(0..p.len().min(20), stun.iter().copied());
        }
        let _ = fremd.try_send_to(&p, ziel);
        // Auch von der Adresse des Browsers selbst.
        if i % 50 == 0 {
            let _ = b.udp.try_send_to(&p, ziel);
            tokio::task::yield_now().await;
        }
    }
    let mut puffer = [0; 1500];
    assert!(tokio::time::timeout(S, fremd.recv_from(&mut puffer)).await.is_err(), "der Rahmen antwortet Fremden");
    assert_eq!(b.fragen("GET", "/api/status", None, &[]).await.unwrap().status, 200);
}

/// ICE-Lite: Ohne eine Frage mit dem richtigen Kennwort geht kein Paket hinaus.
#[tokio::test]
async fn the_frame_never_starts() {
    let d = rahmen(Fristen::default());
    let (dienst, _) = zaehler();
    let (mut b, a) = Browser::neu().await;
    d.verbinden(a, "a".into(), dienst.clone()).await.unwrap();
    // Der Browser hat keine Adresse und schickt nichts.
    b.bis(3 * S, |b| b.gehoert.is_some()).await;
    assert!(b.gehoert.is_none());

    // Falsches Zertifikat: ICE steht, der Kanal geht nie auf.
    let (mut b, mut a) = Browser::neu().await;
    a.abdruck = "ab".repeat(32);
    let r = d.verbinden(a, "b".into(), dienst.clone()).await.unwrap();
    b.antwort(&r);
    assert!(!b.bis(4 * S, |b| b.offen).await, "fremdes Zertifikat");

    // Falsches Kennwort.
    let (mut b, a) = Browser::neu().await;
    let mut r = d.verbinden(a, "c".into(), dienst).await.unwrap();
    r.pwd = "0".repeat(32);
    b.antwort(&r);
    assert!(!b.bis(4 * S, |b| b.offen).await, "falsches Kennwort");
}

/// Kommt ein Paket von außerhalb des Heimnetzes, ist es, als käme keines.
#[tokio::test]
async fn sources_outside_are_ignored() {
    let d = Direkt::mit(hier, |a| a == IpAddr::from(Ipv4Addr::LOCALHOST) && !DRAUSSEN.load(Ordering::SeqCst), Fristen::default());
    static DRAUSSEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let (dienst, _) = zaehler();
    let (mut b, a) = Browser::neu().await;
    let r = d.verbinden(a, "a".into(), dienst.clone()).await.unwrap();
    b.antwort(&r);
    DRAUSSEN.store(true, Ordering::SeqCst);
    b.bis(3 * S, |b| b.gehoert.is_some()).await;
    assert!(b.gehoert.is_none(), "Antwort nach draußen");
    // Ohne Adresse im Heimnetz gibt es gar nichts.
    let (_b, a) = Browser::neu().await;
    assert_eq!(Direkt::neu(|| vec!["203.0.113.9".parse().unwrap(), "127.0.0.1".parse().unwrap(), "fe80::1".parse().unwrap()]).verbinden(a, "a".into(), dienst).await.err(), Some(Fehler::KeinNetz));
}

/// Mit einem echten Browser: Seite öffnen, Verbindung aushandeln, fragen.
/// `ADRESSE=192.168.… BROWSER="<Programm>|<Schalter>|--user-data-dir=ORT" cargo test -p eink-direkt -- --ignored --nocapture a_real_browser`
#[tokio::test]
#[ignore = "braucht einen Browser und ein Netz"]
async fn a_real_browser_gets_through() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    const SEITE: &str = r#"<!doctype html><title>direkt</title><script type=module>
const melden = t => fetch('/fertig', {method: 'POST', body: t});
try {
  const da = performance.now(), pc = new RTCPeerConnection(), k = pc.createDataChannel('eink', {negotiated: true, id: 0, ordered: true});
  k.binaryType = 'arraybuffer';
  await pc.setLocalDescription(await pc.createOffer());
  const s = pc.localDescription.sdp, f = n => s.match(new RegExp('a=' + n + ':(.*)'))[1].trim();
  const r = await (await fetch('/verabreden', {method: 'POST', body: JSON.stringify({ufrag: f('ice-ufrag'), pwd: f('ice-pwd'), abdruck: f('fingerprint').split(' ')[1].replaceAll(':', '').toLowerCase()})})).json();
  const c = r.adressen.map((a, i) => { const [, h, p] = a.match(/^\[?(.*?)\]?:(\d+)$/); return `a=candidate:${i + 1} 1 udp ${2130706431 - i} ${h} ${p} typ host\r\n`; }).join('');
  await pc.setRemoteDescription({type: 'answer', sdp: `v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\na=ice-lite\r\na=group:BUNDLE 0\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\nc=IN IP4 0.0.0.0\r\na=mid:0\r\na=ice-ufrag:${r.ufrag}\r\na=ice-pwd:${r.pwd}\r\na=fingerprint:sha-256 ${r.abdruck.match(/../g).join(':').toUpperCase()}\r\na=setup:passive\r\na=sctp-port:5000\r\na=max-message-size:16389\r\n${c}a=end-of-candidates\r\n`});
  await new Promise((ok, nein) => { k.onopen = ok; setTimeout(() => nein('zu: ' + pc.iceConnectionState + ' ' + pc.connectionState), 10000); });
  const offen = performance.now() - da;
  let platz = 131072, nr = 0, ende, bytes = 0;
  k.onmessage = e => { const d = new DataView(e.data), a = d.getUint8(0); if (a == 5) platz += d.getUint32(5); if (a == 2) bytes += e.data.byteLength - 5; if (a == 3) ende(); };
  const los = (a, n, b) => { const m = new Uint8Array(5 + b.length); m[0] = a; new DataView(m.buffer).setUint32(1, n); m.set(b, 5); k.send(m); };
  const fragen = async (kopf, n) => { platz = 131072; const i = ++nr, fertig = new Promise(ok => ende = ok); los(1, i, new TextEncoder().encode(JSON.stringify(kopf)));
    for (let w = 0; w < n;) { const g = Math.min(16384, n - w); while (platz < g || k.bufferedAmount > 1e6) await new Promise(o => setTimeout(o, 1)); platz -= g; los(2, i, new Uint8Array(g)); w += g; }
    los(3, i, new Uint8Array()); await fertig; };
  let t = performance.now(); for (let i = 0; i < 30; i++) await fragen({m: 'GET', p: '/api/shown.png'}, 0);
  const runter = performance.now() - t; t = performance.now();
  await fragen({m: 'POST', p: '/api/photos', t: 'multipart/form-data; boundary=x', l: 9e6}, 9e6);
  const rauf = performance.now() - t, zu = new Promise(o => k.onclose = o);
  k.send(new Uint8Array([9])); const w = performance.now(); await zu;
  await melden(`gut: offen nach ${offen | 0} ms, 30 Bilder ${bytes >> 10} KB in ${runter | 0} ms, 9 MB hoch in ${rauf | 0} ms, Ende bemerkt nach ${performance.now() - w | 0} ms`);
} catch (e) { await melden('Fehler: ' + e); }
</script>"#;
    fn netz() -> Vec<IpAddr> {
        vec![std::env::var("ADRESSE").expect("ADRESSE: eigene Adresse im Heimnetz").parse().unwrap()]
    }
    /// Beendet den Browser samt Kindern, auch wenn der Test scheitert.
    struct Weg(std::path::PathBuf);
    impl Drop for Weg {
        fn drop(&mut self) {
            let _ = std::process::Command::new("pkill").args(["-f", &self.0.to_string_lossy()]).status();
            std::thread::sleep(S);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    spur();
    netz();
    let d = Direkt::neu(netz);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ort = std::env::temp_dir().join(format!("eink-g-browser-{}", std::process::id()));
    let _weg = Weg(ort.clone());
    let ruf = std::env::var("BROWSER").unwrap();
    let mut teile = ruf.split('|');
    let mut kind = tokio::task::spawn_blocking({
        let (programm, ort, url) = (teile.next().unwrap().to_string(), ort.clone(), format!("http://{}/", l.local_addr().unwrap()));
        let schalter: Vec<String> = teile.map(|t| t.replace("ORT", &ort.to_string_lossy())).collect();
        move || { std::fs::create_dir_all(&ort).unwrap(); std::process::Command::new(programm).args(schalter).arg(url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap() }
    }).await.unwrap();
    let ergebnis = tokio::time::timeout(60 * S, async {
        loop {
            let (mut c, _) = l.accept().await.unwrap();
            let (mut b, mut p) = (Vec::new(), [0; 4096]);
            let (weg, inhalt) = loop {
                let n = c.read(&mut p).await.unwrap_or(0);
                b.extend(&p[..n]);
                let t = String::from_utf8_lossy(&b).into_owned();
                let Some((kopf, rest)) = t.split_once("\r\n\r\n") else { if n == 0 { break (String::new(), String::new()) } else { continue } };
                let l = kopf.lines().find_map(|z| z.to_ascii_lowercase().strip_prefix("content-length: ").map(|l| l.parse::<usize>().unwrap())).unwrap_or(0);
                if rest.len() >= l || n == 0 { break (kopf.split(' ').nth(1).unwrap_or("").to_string(), rest.to_string()) }
            };
            let antwort = match weg.as_str() {
                "/verabreden" => serde_json::to_string(&d.verbinden(Anfrage::lesen(inhalt.as_bytes()).expect("Angaben des Browsers"), "a".into(), zaehler().0).await.unwrap()).unwrap(),
                "/fertig" => inhalt.clone(),
                _ => SEITE.into(),
            };
            let _ = c.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{antwort}", antwort.len()).as_bytes()).await;
            if weg == "/fertig" { return inhalt; }
        }
    }).await;
    let _ = kind.kill();
    let _ = kind.wait();
    println!("ERGEBNIS {ergebnis:?}");
    assert!(ergebnis.unwrap().starts_with("gut"));
}

/// Eine offene, stille Verbindung weckt den Rahmen selten.
#[tokio::test]
async fn an_open_but_quiet_connection_sleeps() {
    let d = rahmen(Fristen::default());
    let (mut b, _) = auf(&d, "a", zaehler().0).await;
    b.fragen("GET", "/api/shown.png", None, &[]).await.unwrap();
    b.bis(3 * S, |_| false).await;
    let vorher = d.0.runden.load(Ordering::Relaxed);
    b.bis(10 * S, |_| false).await;
    let n = d.0.runden.load(Ordering::Relaxed) - vorher;
    println!("{n} mal wach in 10 s");
    assert!(n < 100, "{n}");
    assert_eq!(b.fragen("GET", "/api/status", None, &[]).await.unwrap().status, 200);
}

/// Ein Schub, größer als die Warteschlange von dimpl: Nichts geht verloren, sonst
/// wartete SCTP eine Sekunde auf die Wiederholung.
#[tokio::test]
async fn a_burst_is_not_lost() {
    let d = rahmen(Fristen::default());
    let (mut b, _) = auf(&d, "a", zaehler().0).await;
    let da = Instant::now();
    for _ in 0..3 {
        let e = b.fragen("POST", "/api/photos", Some("multipart/form-data; boundary=x"), &vec![1; 3 << 20]).await.unwrap();
        assert_eq!(e.json()["n"].as_u64(), Some(3 << 20));
    }
    println!("9 MB in {:?}", da.elapsed());
}

/// Ohne Anmeldung: genau ein Text, danach zu. Fragen beantwortet er nicht, und
/// den Angemeldeten nimmt er keinen Platz weg.
#[tokio::test]
async fn a_greeting_is_all_a_stranger_gets() {
    let d = rahmen(Fristen { gruss: 2 * S, gegruesst: S, ..Fristen::default() });
    let text = br#"{"name":"Flur","port":80}"#.to_vec();
    let (mut b, a) = Browser::neu().await;
    let r = d.gruessen(a, text.clone()).await.unwrap();
    assert!(r.adressen.iter().all(|a| a.parse::<SocketAddr>().unwrap().is_ipv4()));
    // Verlängern lässt sich der Gruß nicht, auch nicht ohne Sitzung.
    assert!(!d.weiter(&r.id, "").await);
    b.antwort(&r);
    assert!(b.bis(10 * S, |b| !b.eingang.is_empty()).await);
    let (art, nr, rest) = b.eingang.pop_front().unwrap();
    assert_eq!([&[art][..], &nr.to_be_bytes(), &rest].concat(), text);
    // Von selbst zu, ohne dass der Browser etwas tut.
    b.bis(5 * S, |b| b.zu).await;
    assert!(b.zu && b.eingang.is_empty());

    // Wer fragt, bekommt nichts und fliegt hinaus.
    let (mut b, a) = Browser::neu().await;
    let r = d.gruessen(a, text.clone()).await.unwrap();
    b.antwort(&r);
    assert!(b.bis(10 * S, |b| b.offen).await);
    b.kopf("GET", "/api/status", None, 0);
    b.bis(5 * S, |b| b.zu).await;
    assert!(b.zu && b.eingang.iter().all(|(_, _, t)| !String::from_utf8_lossy(t).contains("\"s\"")));
    ruhig(&d).await;

    // Je vier Plätze zum Grüßen und für Angemeldete, getrennt gezählt.
    let mut halten = Vec::new();
    for i in 0..GRUESSE + 1 {
        let (b, a) = Browser::neu().await;
        assert_eq!(d.gruessen(a, text.clone()).await.is_ok(), i < GRUESSE);
        halten.push(b);
    }
    let (dienst, _) = zaehler();
    for i in 0..ALLE {
        let (b, a) = Browser::neu().await;
        d.verbinden(a, format!("s{i}"), dienst.clone()).await.unwrap();
        halten.push(b);
    }
    // Niemand holt den Gruß ab: Der Platz ist bald wieder frei.
    tokio::time::sleep(5 * S).await;
    let (_b, a) = Browser::neu().await;
    assert!(d.gruessen(a, text).await.is_ok());
}

/// Mehr Pakete auf einmal als ein Zug fasst: Früher las die Schleife eines zu
/// viel und warf es weg, bei Rückstau also jedes 33.
#[tokio::test]
async fn a_long_queue_loses_no_packet() {
    let udp = Udp::oeffnen().unwrap();
    let von = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let viele = 3 * ZUG + 5;
    for i in 0..viele {
        von.send_to(&[i as u8], (Ipv4Addr::LOCALHOST, udp.port)).unwrap();
    }
    let (mut da, mut puffer) = (Vec::new(), [0; 16]);
    while da.len() < viele {
        tokio::time::timeout(S, udp.s.readable()).await.expect("ein Paket fehlt").unwrap();
        let vorher = da.len();
        udp.lesen(&mut puffer, |text, _| da.push(text[0] as usize));
        assert!(da.len() - vorher <= ZUG);
    }
    assert_eq!(da, (0..viele).collect::<Vec<_>>());
}

/// Ein Vermittler, der in beide Richtungen jedes 40. Paket verschluckt.
#[tokio::test]
async fn an_upload_survives_lost_packets() {
    let d = rahmen(Fristen::default());
    let (dienst, n) = zaehler();
    let (mut b, a) = Browser::neu().await;
    let mut r = d.verbinden(a, "a".into(), dienst).await.unwrap();
    let ziel: SocketAddr = r.adressen[0].parse().unwrap();
    let (vorn, hinten) = (UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap(), UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap());
    r.adressen = vec![vorn.local_addr().unwrap().to_string()];
    let weg = tokio::spawn(async move {
        let (mut p, mut q, mut nr, mut quelle) = ([0; 2048], [0; 2048], 0, ziel);
        loop {
            let (hin, l) = tokio::select! {
                Ok((l, von)) = vorn.recv_from(&mut p) => { quelle = von; (true, l) }
                Ok((l, _)) = hinten.recv_from(&mut q) => (false, l),
            };
            nr += 1;
            if nr % 40 == 0 {
                continue;
            }
            let _ = if hin { hinten.send_to(&p[..l], ziel).await } else { vorn.send_to(&q[..l], quelle).await };
        }
    });
    b.antwort(&r);
    assert!(b.bis(10 * S, |b| b.offen).await);
    let e = b.fragen("POST", "/api/photos", Some("multipart/form-data; boundary=x"), &vec![1; 600_001]).await.unwrap();
    assert_eq!((e.json()["n"].as_u64(), n.load(Ordering::SeqCst)), (Some(600_001), 1));
    weg.abort();
}
