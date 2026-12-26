//! Packt die Oberfläche unter `assets/` ins Programm: je Datei Inhalt,
//! gzip-Fassung (falls kleiner), ETag und für HTML die Prüfsummen der
//! eingebetteten Skripte und Stile für die Inhalts-Sicherheitsrichtlinie.
//!
//! Dazu ein Bündel (`pack`): alle ES-Module in `js/alles.js`, alle Stile in
//! `css/alles.css`, alle Vorlagen in `templates/alle.json`. `index.html` und
//! `login.html` verweisen darauf unter `/static/v-<kennung>/`; die Kennung
//! ändert sich mit dem Inhalt, darum darf der Browser alles behalten.
//! Entwicklungsserver und Tests nehmen die Einzeldateien.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

#[path = "bundle.rs"]
mod bundle;

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=bundle.rs");

    let mut files = Vec::new();
    collect(&root, "", &mut files);
    files.sort();

    let mut all = BTreeMap::new();
    for (name, path) in files {
        println!("cargo:rerun-if-changed={}", path.display());
        // Eine Datei, die gerade umbenannt wird, fehlt einfach.
        if let Ok(data) = fs::read(path) {
            all.insert(name, data);
        }
    }
    check_templates(&all);
    let version = pack(&mut all);

    let mut code = format!("pub static VERSION: &str = {version:?};\n");
    code.push_str("pub static ASSETS: &[Asset] = &[\n");
    for (i, (name, data)) in all.iter().enumerate() {
        let plain = out.join(format!("asset-{i}"));
        fs::write(&plain, data).unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        gz.write_all(data).unwrap();
        let gz = gz.finish().unwrap();
        let gzip = if gz.len() < data.len() {
            let p = out.join(format!("asset-{i}.gz"));
            fs::write(&p, &gz).unwrap();
            format!("Some(include_bytes!({:?}))", p.display().to_string())
        } else {
            "None".into()
        };
        let (scripts, styles) = if name.ends_with(".html") {
            let text = String::from_utf8_lossy(data);
            (hashes(&text, "script"), hashes(&text, "style"))
        } else {
            (String::new(), String::new())
        };
        writeln!(
            code,
            "Asset {{ path: {name:?}, etag: {etag:?}, plain: include_bytes!({plain:?}), \
             gzip: {gzip}, scripts: {scripts:?}, styles: {styles:?} }},",
            etag = format!("\"{:016x}\"", fnv(data)),
            plain = plain.display().to_string(),
        )
        .unwrap();
    }
    code.push_str("];\n");
    fs::write(out.join("assets.rs"), code).unwrap();
}

fn collect(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        if name.starts_with('.') || name.ends_with('~') || name.ends_with(".tmp") || name.ends_with(".md") {
            continue;
        }
        let path = entry.path();
        let name = format!("{prefix}{name}");
        if path.is_dir() {
            collect(&path, &format!("{name}/"), out);
        } else {
            out.push((name, path));
        }
    }
}

type Files = BTreeMap<String, Vec<u8>>;

/// Einträge aus `templates/index.json`: Text des Eintrags, Kennung und Pfad
/// ohne Endung (`dir` ist ein Unterordner).
fn template_entries(all: &Files) -> Vec<(String, String)> {
    let Some(index) = all.get("templates/index.json") else { return Vec::new() };
    let index = std::str::from_utf8(index).expect("templates/index.json ist kein Text");
    let (mut out, mut depth, mut start, mut quoted, mut escaped) = (Vec::new(), 0, 0, false, false);
    for (i, c) in index.char_indices() {
        if quoted {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => quoted = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            '{' => {
                if depth == 0 {
                    start = i;
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let entry = &index[start..=i];
                    let field = |k: &str| {
                        let rest = entry.split_once(&format!("\"{k}\""))?.1;
                        rest.split('"').nth(1).map(str::to_string)
                    };
                    let id = field("id").unwrap_or_else(|| panic!("Vorlage ohne id: {entry}"));
                    let dir = field("dir").map_or(String::new(), |d| format!("{d}/"));
                    out.push((entry.to_string(), format!("templates/{dir}{id}")));
                }
            }
            _ => {}
        }
    }
    out
}

/// Jede Vorlage im Verzeichnis braucht ihre Seite und beide Vorschaubilder,
/// sonst zeigt die Auswahl Lücken. Im Entwicklungsbau nur ein Hinweis: Dort
/// entstehen Vorlagen gerade erst.
fn check_templates(all: &Files) {
    let missing: Vec<String> = template_entries(all)
        .iter()
        .flat_map(|(_, path)| [".json", ".webp", "-farbe.webp"].map(|end| format!("{path}{end}")))
        .filter(|f| !all.contains_key(f))
        .collect();
    if missing.is_empty() {
        return;
    }
    let text = format!("Dateien zu Vorlagen aus templates/index.json fehlen: {}", missing.join(", "));
    if env::var("PROFILE").as_deref() == Ok("release") {
        panic!("{text}");
    }
    println!("cargo:warning={text}");
}

/// Ergänzt die Bündel und liefert ihre Kennung.
fn pack(all: &mut Files) -> String {
    let text = |all: &Files, name: &str| String::from_utf8(all[name].clone()).unwrap();
    let modules: Vec<String> =
        all.keys().filter(|n| n.starts_with("js/") && n.ends_with(".js")).cloned().collect();
    let known: BTreeSet<&str> = modules.iter().map(String::as_str).collect();
    let mut js = String::from(
        "// Beim Bau aus den Dateien unter js/ zusammengesetzt (build.rs).\n\
         const all = {}; const done = {};\n\
         const need = (n) => { if (!done[n]) { done[n] = {}; all[n](done[n], new URL(`../${n}`, import.meta.url).href); } return done[n]; };\n",
    );
    let mut graph = BTreeMap::new();
    for name in &modules {
        let (body, needs) = bundle::module(name, &text(all, name));
        for n in &needs {
            assert!(known.contains(n.as_str()), "{name}: Modul {n} fehlt");
        }
        graph.insert(name.clone(), needs);
        writeln!(js, "all[{name:?}] = (out, here) => {{\n{body}\n}};").unwrap();
    }
    for name in &modules {
        no_cycle(&graph, name, &mut Vec::new());
    }
    js.push_str("need(document.documentElement.dataset.start);\n");

    // Erst der Kern, dann die Bereiche, wie beim Nachladen.
    let mut css = text(all, "css/app.css");
    for name in all.keys().filter(|n| n.starts_with("js/") && n.ends_with(".css")) {
        let part = text(all, name);
        assert!(!part.contains("url("), "{name}: Adressen in Bereichsstilen gehen im Bündel nicht");
        css.push('\n');
        css.push_str(&part);
    }
    let templates = templates(all);
    all.insert("js/alles.js".into(), js.into_bytes());
    all.insert("css/alles.css".into(), css.into_bytes());
    if let Some(t) = templates {
        all.insert("templates/alle.json".into(), t.into_bytes());
    }

    // Über alles, was unter der Kennung ausgeliefert wird.
    let mut every = Vec::new();
    for (name, data) in all.iter() {
        every.extend_from_slice(name.as_bytes());
        every.extend_from_slice(data);
    }
    let version = format!("{:016x}", fnv(&every));
    for (page, start) in [("index.html", "js/core/app.js"), ("login.html", "js/core/login.js")] {
        let html: String = text(all, page)
            .lines()
            .filter(|l| !l.contains("rel=\"modulepreload\""))
            .map(|l| format!("{l}\n"))
            .collect();
        let entry = format!("/static/{start}");
        assert!(html.contains(&entry) && html.contains("<html "), "{page}: Einstieg fehlt");
        let html = html
            .replace("<html ", &format!("<html data-start=\"{start}\" "))
            .replace(&entry, "/static/js/alles.js")
            .replace("/static/css/app.css", "/static/css/alles.css")
            .replace("/static/", &format!("/static/v-{version}/"));
        all.insert(page.into(), html.into_bytes());
    }
    version
}

/// Im Kreis eingebundene Module bekämen im Bündel leere Werte.
fn no_cycle(graph: &BTreeMap<String, Vec<String>>, name: &str, path: &mut Vec<String>) {
    assert!(!path.iter().any(|p| p == name), "Module im Kreis: {path:?} -> {name}");
    path.push(name.into());
    for n in &graph[name] {
        no_cycle(graph, n, path);
    }
    path.pop();
}

/// Verzeichnis und Vorlagen in einer Datei, so wie `baukasten/vorlagen.js` sie verbindet.
fn templates(all: &Files) -> Option<String> {
    let mut list = Vec::new();
    for (entry, path) in template_entries(all) {
        let design = std::str::from_utf8(all.get(&format!("{path}.json"))?).ok()?;
        let body = design.trim().strip_prefix('{')?.strip_suffix('}')?.trim_end();
        // Der spätere Schlüssel gewinnt: Name und Text aus dem Verzeichnis.
        list.push(format!("{{{body},{}", &entry[1..]));
    }
    Some(format!("[{}]", list.join(",")))
}

fn fnv(data: &[u8]) -> u64 {
    data.iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// `'sha256-…'` je nicht leerem `<tag>…</tag>`, durch Leerzeichen getrennt.
fn hashes(html: &str, tag: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let (open, close) = (format!("<{tag}"), format!("</{tag}"));
    let mut out = String::new();
    let mut at = 0;
    while let Some(start) = lower[at..].find(&open).map(|i| i + at) {
        let Some(body) = lower[start..].find('>').map(|i| start + i + 1) else { break };
        let Some(end) = lower[body..].find(&close).map(|i| body + i) else { break };
        if end > body {
            // Browser rechnen über den Text nach Vereinheitlichung der Zeilenenden.
            let text = html[body..end].replace("\r\n", "\n");
            let _ = write!(out, " 'sha256-{}'", base64(&sha256(text.as_bytes())));
        }
        at = end;
    }
    out
}

fn base64(data: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= c.len() {
                out.push(ABC[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 64];
        for (i, word) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes(word.try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let [a, b, c, d, e, f, g, hh] = v;
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add((e & f) ^ (!e & g))
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let t2 = s0.wrapping_add((a & b) ^ (a & c) ^ (b & c));
            v = [t1.wrapping_add(t2), a, b, c, d.wrapping_add(t1), e, f, g];
        }
        for (x, y) in h.iter_mut().zip(v) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0; 32];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}
