//! Jede Datei steckt nur einmal im Programm: Wer kein gzip kann, bekommt
//! trotzdem genau die Quelle.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use flate2::read::GzDecoder;

use super::support::{Request, Response, Server};
use crate::assets::{Content, ASSETS, VERSION};

fn source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets")
}

fn etag(data: &[u8]) -> String {
    let sum = data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    format!("\"{sum:016x}\"")
}

/// Kopf ohne Datum.
fn head(r: &Response) -> Vec<(String, String)> {
    let mut h = r.headers.clone();
    h.retain(|(k, _)| k != "date");
    h.sort();
    h
}

#[test]
fn every_file_arrives_byte_for_byte_with_and_without_gzip() {
    let s = Server::signed_in();
    let (mut same, mut packed) = (0, 0);
    for a in ASSETS {
        let path = format!("/static/{}", a.path);
        let ask = |method: &str, encoding: &str, etag: &str| {
            s.send(Request::new(method, &path).header("Accept-Encoding", encoding).header("If-None-Match", etag))
        };
        for encoding in ["", "identity", "br, gzip;q=0"] {
            let plain = ask("GET", encoding, "");
            assert_eq!((plain.status, plain.header("content-encoding")), (200, ""), "{path}");
            assert_eq!(plain.header("content-length"), plain.body.len().to_string(), "{path}");
            assert_eq!(plain.header("transfer-encoding"), "", "{path}");
            assert_eq!(plain.header("vary"), "Accept-Encoding", "{path}");
            assert_eq!(plain.header("cache-control"), "no-cache", "{path}");
            // Die Kennung stammt aus dem Inhalt vor dem Packen, auch bei den Bündeln.
            assert_eq!(plain.header("etag"), etag(&plain.body), "{path}");
            if encoding.is_empty() && !["index.", "login."].iter().any(|p| a.path.starts_with(p)) && a.path != "js/texte-de.js" {
                if let Ok(want) = std::fs::read(source().join(a.path)) {
                    assert!(plain.body == want, "{path}: anders als die Quelle");
                    same += 1;
                }
            }
        }
        let plain = ask("GET", "", "");
        let gz = ask("GET", "gzip, br", "");
        assert_eq!((gz.status, gz.header("vary")), (200, "Accept-Encoding"), "{path}");
        assert_eq!(gz.header("content-length"), gz.body.len().to_string(), "{path}");
        assert_eq!(gz.header("content-type"), plain.header("content-type"), "{path}");
        assert_eq!(gz.header("content-security-policy"), plain.header("content-security-policy"), "{path}");
        if matches!(a.content, Content::Gzip(_)) {
            packed += 1;
            assert_eq!(gz.header("content-encoding"), "gzip", "{path}");
            assert!(gz.body.len() < plain.body.len(), "{path}");
            assert_eq!(gz.header("etag"), format!("{}-gz\"", plain.header("etag").trim_end_matches('"')), "{path}");
            let mut out = Vec::new();
            GzDecoder::new(&gz.body[..]).read_to_end(&mut out).unwrap();
            assert!(out == plain.body, "{path}: gepackt und entpackt verschieden");
        } else {
            assert_eq!(gz.header("content-encoding"), "", "{path}");
            assert!(gz.body == plain.body && gz.header("etag") == plain.header("etag"), "{path}");
        }
        for (encoding, full) in [("", &plain), ("gzip", &gz)] {
            let h = ask("HEAD", encoding, "");
            assert_eq!((h.status, h.body.len()), (200, 0), "{path}");
            assert_eq!(head(&h), head(full), "{path}");
            let again = ask("GET", encoding, full.header("etag"));
            assert_eq!((again.status, again.body.len()), (304, 0), "{path}");
            assert_eq!(again.header("etag"), full.header("etag"), "{path}");
        }
    }
    assert_eq!(same, ASSETS.len() - 11, "bis auf acht Seiten, zwei Bündel und die deutschen Texte hat alles eine Quelle");
    assert!(packed > 150, "{packed}");
}

#[test]
fn only_what_the_bundle_contains_is_left_out() {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let name = e.file_name().into_string().unwrap();
            if name.starts_with('.') || [".md", ".tmp", "~"].iter().any(|x| name.ends_with(x)) {
                continue;
            }
            if e.path().is_dir() {
                walk(&e.path(), &format!("{prefix}{name}/"), out);
            } else {
                out.push(format!("{prefix}{name}"));
            }
        }
    }
    let s = Server::signed_in();
    let js = s.get(&format!("/static/v-{VERSION}/js/alles.js")).text();
    let css = s.get(&format!("/static/v-{VERSION}/css/alles.css")).text();
    let mut all = Vec::new();
    walk(&source(), "", &mut all);
    let mut left_out = 0;
    for name in all.iter().filter(|n| crate::assets::find(n).is_none()) {
        if name.starts_with("texte/") || ["index.html", "login.html", "frames.html"].contains(&name.as_str()) {
            continue; // one page per language, tested below
        }
        left_out += 1;
        if name.ends_with(".js") {
            assert!(js.contains(&format!("all[{name:?}] = ")), "{name}");
        } else {
            assert!(name.ends_with(".css"), "{name}");
            assert!(css.contains(&std::fs::read_to_string(source().join(name)).unwrap()), "{name}");
        }
    }
    assert!(left_out > 100, "{left_out}");
    assert_eq!(s.get("/static/js/core/app.js").status, 404);
}

#[test]
fn the_page_follows_the_choice_then_the_browser() {
    let s = Server::signed_in();
    let ask = |path: &str, cookie: &str, accept: &str| {
        s.send(Request::new("GET", path).header("Cookie", &format!("{}; {cookie}", s.cookie)).header("Accept-Language", accept))
    };
    for path in ["/designer", "/login", "/frames"] {
        for (cookie, accept, lang) in [("", "", "de"), ("", "de-DE,de;q=0.9,en;q=0.8", "de"), ("", "en-US,en", "en"), ("", "fr-FR", "en"), ("eink_sprache=de", "en", "de"), ("eink_sprache=en", "de", "en")] {
            let r = ask(path, cookie, accept);
            let html = r.text();
            assert_eq!(r.status, 200);
            assert!(html.contains("<html data-start=\"") && html.contains(&format!("lang=\"{lang}\" data-display=\"de\"")), "{path} {cookie} {accept}: {html}");
            assert!(!html.contains("[["), "{html}");
            assert_eq!(html.contains("Turn on JavaScript"), lang == "en");
            assert_eq!(html.contains("texte-de.js"), lang == "de" || path == "/designer");
            assert_eq!(r.header("vary"), "Accept-Encoding, Accept-Language, Cookie");
            assert_eq!(r.header("set-cookie").starts_with(cookie) && !cookie.is_empty(), !cookie.is_empty(), "{}", r.header("set-cookie"));
        }
    }
    let (de, en) = (ask("/designer", "", "de"), ask("/designer", "", "en"));
    assert_ne!(de.header("etag"), en.header("etag"));
    let words = de.text().split("src=\"").find(|p| p.contains("texte-de")).unwrap().split('"').next().unwrap().to_string();
    assert!(s.get(&words).text().starts_with("globalThis.texteDe = {"));
}

/// Bereiche gab es für die Oberfläche nie: Es kommt immer alles.
#[test]
fn a_range_gets_the_whole_file() {
    let s = Server::signed_in();
    let whole = s.get("/static/lizenzen.txt");
    for encoding in ["", "gzip"] {
        let r = s.send(Request::new("GET", "/static/lizenzen.txt").header("Accept-Encoding", encoding).header("Range", "bytes=10-19"));
        assert_eq!((r.status, r.header("content-range"), r.header("accept-ranges")), (200, "", ""));
        assert_eq!(r.body.len() < whole.body.len(), encoding == "gzip");
    }
}

/// Wer mitten im Entpacken geht oder dieselbe Leitung weiter benutzt, stört nichts.
#[test]
fn unpacking_survives_leaving_and_keeps_the_connection() {
    let s = Server::signed_in();
    let want = std::fs::read(source().join("lizenzen.txt")).unwrap();
    let ask = format!("GET /static/lizenzen.txt HTTP/1.1\r\nHost: {}\r\n\r\n", s.host());
    for _ in 0..20 {
        let mut c = s.connect();
        c.write_all(ask.as_bytes()).unwrap();
        c.read_exact(&mut [0; 2000]).unwrap();
    }
    let mut c = s.connect();
    for _ in 0..3 {
        c.write_all(ask.as_bytes()).unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut b = [0];
            c.read_exact(&mut b).unwrap();
            head.push(b[0]);
        }
        let mut body = vec![0; want.len()];
        c.read_exact(&mut body).unwrap();
        assert!(body == want);
    }
}

/// Auf dem Startbildschirm: Symbol und Name ohne Anmeldung, denn Browser holen beides ohne Cookie.
#[test]
fn the_pages_can_be_put_on_the_home_screen() {
    let s = Server::signed_in();
    let html = |path: &str| s.get(path).text();
    let open = |path: &str| s.send(Request::new("GET", path));
    let href = |html: &str, rel: &str| html.split(&format!("rel=\"{rel}\" href=\"")).nth(1).map(|r| r.split('"').next().unwrap().to_string());
    for path in ["/designer", "/login", "/frames"] {
        let page = html(path);
        assert!(page.contains("name=\"apple-mobile-web-app-title\" content=\"Paper Pictures\""), "{path}");
        let icon = open(&href(&page, "apple-touch-icon").unwrap());
        assert_eq!((icon.status, icon.header("content-type")), (200, "image/png"), "{path}");
        let manifest = href(&page, "manifest");
        // Sein Anfang ist `/`, also dieser eine Rahmen. Wer die Auswahl ablegt, will die Auswahl.
        assert_eq!(manifest.is_none(), path == "/frames", "{path}");
        let Some(manifest) = manifest else { continue };
        let r = open(&manifest);
        assert_eq!((r.status, r.header("content-type")), (200, "application/manifest+json"));
        let m = r.json();
        assert_eq!((&m["name"], &m["short_name"], &m["start_url"], &m["display"]), (&"Paper Pictures".into(), &"Paper Pictures".into(), &"/".into(), &"standalone".into()));
        for i in m["icons"].as_array().unwrap() {
            let r = open(i["src"].as_str().unwrap());
            let side = u32::from_be_bytes(r.body[16..20].try_into().unwrap());
            assert_eq!((r.status, r.header("content-type"), format!("{side}x{side}")), (200, "image/png", i["sizes"].as_str().unwrap().to_string()));
        }
    }
    // Der Anfang bleibt auf derselben Adresse, ob Name oder IP.
    for host in ["kueche.local".to_string(), s.host()] {
        assert_eq!(s.send(s.authed("GET", "/").header("Host", &host)).header("location"), "/designer", "{host}");
        assert_eq!(s.send(Request::new("GET", "/designer").header("Host", &host)).header("location"), "/login", "{host}");
    }
}
