//! `eink render`: eine Seite oder der ganze Fallkatalog als PNG, ohne echte
//! Uhr und ohne Netz. Derselbe Renderer wie Vorschau und Panel.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eink_core::*;
use eink_sources::HttpFetcher;
use jiff::{Timestamp, Zoned};
use serde::Deserialize;
use serde_json::Value;

use crate::engine::GRAY_LEVELS;

/// `case.json`. Genau eines von `design`, `template`, `photo`, `screen`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Case {
    pub title: String,
    /// Design als Objekt oder Dateiname im Fallordner.
    pub design: Option<Value>,
    pub template: Option<String>,
    /// Eigenschaften, die ein Mensch nach der Vorlage ausfüllt: je Element.
    pub set: BTreeMap<String, serde_json::Map<String, Value>>,
    pub photo: Option<String>,
    pub screen: Option<Screen>,
    /// `true` = eingebautes Datum-Bild.
    pub builtin: bool,
    pub at: Option<Zoned>,
    pub clock_ok: Option<bool>,
    pub quiet: bool,
    /// Vorgabe: mono und gray4.
    pub modes: Option<Vec<PanelMode>>,
    pub expect: Vec<String>,
    /// Stand je Quelle, Schlüssel = Dateiname ohne Endung. Vorgabe: `at`.
    pub fetched_at: BTreeMap<String, Timestamp>,
    /// Seit wann die Quelle ausfällt.
    pub failing_since: BTreeMap<String, Timestamp>,
}

/// Bilder und Schriften aus Ordnern, der erste Treffer gilt. `photos.json`
/// im ersten Ordner: Einstellungen je Foto.
pub struct Folders {
    dirs: Vec<PathBuf>,
    photos: BTreeMap<String, PhotoExtra>,
    seen: std::sync::Mutex<HashMap<String, Option<Arc<Decoded>>>>,
}

impl Folders {
    pub fn new(dirs: Vec<PathBuf>) -> Self {
        let photos = dirs
            .first()
            .and_then(|d| std::fs::read(d.join("photos.json")).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Folders { dirs, photos, seen: Default::default() }
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
            return None;
        }
        self.dirs.iter().find_map(|d| std::fs::read(d.join(name)).ok())
    }
}

impl MediaView for Folders {
    fn image(&self, name: &str) -> Option<Arc<Decoded>> {
        let mut seen = crate::engine::lock(&self.seen);
        seen.entry(name.into())
            .or_insert_with(|| decode_image(&self.read(name)?).ok().map(Arc::new))
            .clone()
    }
    fn photo(&self, name: &str) -> PhotoExtra {
        self.photos.get(name).cloned().unwrap_or_default()
    }
    fn font(&self, name: &str) -> Option<Arc<Vec<u8>>> {
        self.read(name).map(Arc::new)
    }
    fn album(&self, _: &str) -> Vec<PhotoKey> {
        let mut names: Vec<_> = self
            .dirs
            .iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".png") || n.ends_with(".jpg"))
            .collect();
        names.sort();
        names.dedup();
        names
            .into_iter()
            .map(|name| PhotoKey { name, taken_at: None, uploaded_at: Timestamp::UNIX_EPOCH })
            .collect()
    }
}

impl Catalog for Folders {
    fn design_exists(&self, _: &str) -> bool {
        false
    }
    fn album(&self, id: &str) -> Vec<PhotoKey> {
        MediaView::album(self, id)
    }
}

struct Sources(HashMap<SourceKey, Arc<Fetched>>);

impl SourceView for Sources {
    fn get(&self, key: &SourceKey) -> Option<Arc<Fetched>> {
        self.0.get(key).cloned()
    }
}

/// Liefert die Rohantworten eines Ordners, damit sie durch die echten Parser
/// laufen. Endet mit dem Programm.
struct Replay {
    base: String,
    dir: PathBuf,
}

impl Replay {
    fn start(dir: &Path) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let base = format!("http://{}", listener.local_addr()?);
        let root = dir.to_path_buf();
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut r = BufReader::new(&s);
                let mut first = String::new();
                let _ = r.read_line(&mut first);
                let mut line = String::new();
                while r.read_line(&mut line).is_ok_and(|n| n > 2) {
                    line.clear();
                }
                let path = first.split(' ').nth(1).unwrap_or("/");
                let path = path.split('?').next().unwrap_or("/").trim_start_matches('/');
                let body = answer(&root, path);
                let (code, body) = body.map_or(("404 Not Found", Vec::new()), |b| ("200 OK", b));
                let head = format!(
                    "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes()).and_then(|()| s.write_all(&body));
            }
        });
        Ok(Replay { base, dir: dir.into() })
    }

    /// Datei zu einer Quelle: gleicher Name wie in der Adresse, sonst der
    /// übliche.
    fn file(&self, url: &str, usual: &str) -> String {
        let name = url.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("");
        if !name.is_empty() && self.dir.join(name).is_file() {
            name.into()
        } else {
            usual.into()
        }
    }
}

fn answer(root: &Path, path: &str) -> Option<Vec<u8>> {
    if let Some(entity) = path.strip_prefix("api/states/") {
        let all: Vec<Value> = serde_json::from_slice(&std::fs::read(root.join("hass.json")).ok()?).ok()?;
        let one = all.iter().find(|s| s["entity_id"] == entity)?;
        return serde_json::to_vec(one).ok();
    }
    (!path.contains("..")).then(|| std::fs::read(root.join(path)).ok())?
}

fn stem(file: &str) -> &str {
    file.rsplit_once('.').map_or(file, |(s, _)| s)
}

/// Alle Quellen der Seite aus `dir`; was dort fehlt, ist ausgefallen.
fn load(keys: &[SourceKey], dir: &Path, at: &Zoned, case: &Case) -> Result<Sources, String> {
    let mut map = HashMap::new();
    if keys.is_empty() {
        return Ok(Sources(map));
    }
    let err = |e: std::io::Error| e.to_string();
    let replay = Replay::start(dir).map_err(err)?;
    // Eigener Ordner nur für den Zugang zu Home Assistant und die Zeitzone.
    let temp = std::env::temp_dir().join(format!("eink-render-{}", std::process::id()));
    let store = Store::open(&temp).map_err(|e| format!("{e:?}"))?;
    let zone = at.time_zone().iana_name().unwrap_or("UTC").to_string();
    let _ = store.edit_prefs(|p| p.timezone = zone);
    if dir.join("hass.json").is_file() {
        let _ = store.set_hass(&HassConfig { base_url: replay.base.clone(), token: "test".into() });
    }
    let mut fetcher = HttpFetcher::new(store).with_weather_url(format!("{}/wetter.json", replay.base));
    for key in keys {
        let (name, local) = match key {
            SourceKey::Weather { .. } => ("wetter.json".into(), key.clone()),
            SourceKey::Calendar { url } => {
                let f = replay.file(url, "kalender.ics");
                (f.clone(), SourceKey::Calendar { url: format!("{}/{f}", replay.base) })
            }
            SourceKey::News { url } => {
                let f = replay.file(url, "news.xml");
                (f.clone(), SourceKey::News { url: format!("{}/{f}", replay.base) })
            }
            SourceKey::Json { url } => {
                let f = replay.file(url, "daten.json");
                (f.clone(), SourceKey::Json { url: format!("{}/{f}", replay.base) })
            }
            SourceKey::Hass { .. } => ("hass.json".into(), key.clone()),
            SourceKey::System => ("system.json".into(), key.clone()),
        };
        let fetched_at = case.fetched_at.get(stem(&name)).copied().unwrap_or(at.timestamp());
        let result = match key {
            SourceKey::System => Ok(SourceData::System(system(dir))),
            _ => fetcher.fetch(&local, fetched_at),
        };
        let failing = case.failing_since.get(stem(&name)).copied();
        let (data, error, failing_since) = match result {
            Ok(d) => (d, failing.map(|_| FetchError::Offline), failing),
            Err(e) => (SourceData::None, Some(e), failing.or(Some(fetched_at))),
        };
        map.insert(key.clone(), Arc::new(Fetched { data, fetched_at, failing_since, error }));
    }
    let _ = std::fs::remove_dir_all(temp);
    Ok(Sources(map))
}

/// Nie die Werte dieses Rechners, sonst wäre kein Bild wie das andere.
fn system(dir: &Path) -> SystemInfo {
    std::fs::read(dir.join("system.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(SystemInfo {
            load: [0.12, 0.08, 0.05],
            mem_used_mb: 96,
            mem_total_mb: 427,
            temp_c: Some(38.5),
            uptime_s: 273_600,
            hostname: "rahmen".into(),
        })
}

/// Ordner, aus denen ein Fall schöpft.
pub struct Paths {
    pub sources: PathBuf,
    pub media: Vec<PathBuf>,
    pub templates: PathBuf,
    /// Hier liegen Designdateien, die `case.json` nur nennt.
    pub base: PathBuf,
}

impl Case {
    fn page(&self, p: &Paths) -> Result<Page, String> {
        let read = |path: &Path| -> Result<Value, String> {
            let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", path.display()))
        };
        let given = [
            self.design.is_some(),
            self.template.is_some(),
            self.photo.is_some(),
            self.screen.is_some(),
            self.builtin,
        ];
        if given.iter().filter(|g| **g).count() != 1 {
            return Err("genau eines von design, template, photo, screen, builtin angeben".into());
        }
        let raw = match (&self.design, &self.template) {
            (Some(Value::String(name)), _) => read(&p.base.join(name))?,
            (Some(v), _) => v.clone(),
            (_, Some(name)) => read(&p.templates.join(format!("{name}.json")))?,
            _ => {
                return Ok(match (&self.photo, &self.screen) {
                    (Some(name), _) => Page::Photo(name.clone()),
                    (_, Some(s)) => Page::Screen(s.clone()),
                    _ => Page::Builtin,
                })
            }
        };
        let mut raw = raw;
        for (id, props) in &self.set {
            let elements = raw["elements"].as_array_mut().ok_or("Design ohne Elemente")?;
            let e = elements.iter_mut().find(|e| e["id"] == *id).ok_or(format!("Element {id} fehlt"))?;
            for (k, v) in props {
                e["properties"][k] = v.clone();
            }
        }
        let d = serde_json::from_value::<Design>(raw).map_err(|e| format!("Design: {e}"))?;
        Ok(Page::Design(Arc::new(d)))
    }

    /// Rendert in jedem Modus; ohne `at` ein Fehler.
    pub fn render(&self, modes: &[PanelMode], p: &Paths) -> Result<Vec<Rendered>, String> {
        let at = self.at.as_ref().ok_or("\"at\" fehlt, das Ergebnis hinge von der Uhr ab")?;
        let page = self.page(p)?;
        let media = Folders::new(p.media.clone());
        let sources = load(&eink_render::sources_of(&page, &media), &p.sources, at, self)?;
        Ok(modes
            .iter()
            .map(|&mode| {
                eink_render::render(&RenderInput {
                    lang: eink_core::Lang::De,
                    page: &page,
                    at,
                    clock_ok: self.clock_ok.unwrap_or(true),
                    quiet: self.quiet,
                    seconds: None,
                    panel: &PanelProfile {
                        gray_levels: Some(GRAY_LEVELS),
                        ..PanelProfile::new(mode)
                    },
                    sources: &sources,
                    media: &media,
                })
            })
            .collect())
    }
}

pub fn mode_name(m: PanelMode) -> &'static str {
    match m {
        PanelMode::Mono => "mono",
        PanelMode::Gray4 => "gray4",
        PanelMode::Color6 => "color6",
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

/// Rendert jeden Ordner mit `case.json` unter `cases` nach `out`, dazu
/// `index.html`, `hashes.json` und je Fall die Lage der Elemente. Liefert die
/// Fehler; die übrigen Fälle entstehen trotzdem.
pub fn run_all(cases: &Path, templates: &Path, out: &Path) -> Result<(usize, Vec<String>), String> {
    let err = |e: std::io::Error| format!("{}: {e}", cases.display());
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut dirs: Vec<_> = std::fs::read_dir(cases)
        .map_err(err)?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.join("case.json").is_file())
        .collect();
    dirs.sort();
    let shared = cases.join("../media");
    let mut hashes = BTreeMap::new();
    let mut problems = Vec::new();
    let mut html = String::from(
        "<!doctype html><html lang=\"de\"><meta charset=\"utf-8\"><title>Fallkatalog</title>\
         <style>body{font:15px sans-serif;margin:24px}img{width:400px;border:1px solid #999;margin:4px}</style>\
         <h1>Fallkatalog</h1>\n",
    );
    for dir in &dirs {
        let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let result = (|| -> Result<(), String> {
            let raw = std::fs::read(dir.join("case.json")).map_err(|e| e.to_string())?;
            let case: Case = serde_json::from_slice(&raw).map_err(|e| format!("case.json: {e}"))?;
            let modes = case.modes.clone().unwrap_or(vec![PanelMode::Mono, PanelMode::Gray4]);
            let paths = Paths {
                sources: dir.join("sources"),
                media: vec![dir.join("media"), shared.clone()],
                templates: templates.into(),
                base: dir.clone(),
            };
            html += &format!("<h2>{} <small>{name}</small></h2>\n", escape(&case.title));
            for (r, m) in case.render(&modes, &paths)?.iter().zip(&modes) {
                let file = format!("{name}.{}", mode_name(*m));
                let write = |f: String, b: Vec<u8>| {
                    std::fs::write(out.join(&f), b).map_err(|e| format!("{f}: {e}"))
                };
                write(format!("{file}.png"), png(&r.frame))?;
                write(format!("{file}.boxes.json"), serde_json::to_vec_pretty(&r.boxes).unwrap_or_default())?;
                html += &format!("<img src=\"{file}.png\" alt=\"{file}\">");
                hashes.insert(file, r.frame.hash().to_string());
            }
            html += "<ul>";
            for e in &case.expect {
                html += &format!("<li>{}</li>", escape(e));
            }
            html += "</ul>\n";
            Ok(())
        })();
        if let Err(e) = result {
            problems.push(format!("{name}: {e}"));
        }
    }
    let list = serde_json::to_vec_pretty(&hashes).unwrap_or_default();
    std::fs::write(out.join("index.html"), html)
        .and_then(|()| std::fs::write(out.join("hashes.json"), list))
        .map_err(|e| e.to_string())?;
    Ok((dirs.len(), problems))
}

pub fn png(f: &Frame) -> Vec<u8> {
    f.to_png(Look::Panel)
}
