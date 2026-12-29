//! Einziger Zugang zu `data/`. Kleine Dateien liegen zusätzlich im Speicher;
//! je Ordner darf es deshalb nur einen Prozess mit einem [`Store`] geben.

mod bundled;
mod designs;
mod diary;
mod doc;
mod fs;
mod pages;
mod photos;
mod shelf;
mod space;
mod spiegel;
mod sync;
mod templates;
mod versions;
mod views;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::frame::{Fnv, Frame, Look, PanelMode};
use crate::media::MediaMeta;
use crate::photos::PhotoBook;
use crate::plan::{Override, Plan};
use crate::record::PanelRecord;
use crate::settings::{HassConfig, Prefs, Settings};
use crate::source::{Fetched, SourceKey};
use crate::leben::{leer, Frueher, Leben};
use crate::wear::Wear;

use designs::Designs;
pub use bundled::{bundled_bytes, is_bundled, BUNDLED_ALBUM};
pub use designs::{DesignCard, DesignPatch, GonePage, HistorySnapshot};
pub use diary::{Diary, DiaryEvent};
use doc::Doc;
pub use fs::{write_atomic, SECRET};
pub use pages::{PageBook, PageFolder};
pub use photos::{Added, PhotoUses, TempUpload};
pub use shelf::{valid_album_id, valid_page_id, valid_photo_name};
pub use spiegel::{Ended, Mirrored};
pub use space::{Share, Storage, StorageLevel};
#[cfg(feature = "testing")]
pub use fs::fault;
pub use templates::{OwnTemplate, TemplatePatch, OWN_TEMPLATE};
pub use sync::{Local, LocalBlob, Put};
pub use versions::{HistoryEntry, HistoryPage};

/// Dateien der Go-Version, die vor dem ersten Schreiben gesichert werden.
const GO_FILES: [&str; 4] = ["settings.json", "media_meta.json", "auth.json", "hass.json"];
const BACKUP: &str = "before-rust";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    NotFound,
    /// Name oder Kennung ist leer oder enthält unzulässige Zeichen.
    BadName,
    TooLarge,
    /// Kein lesbares PNG oder JPEG bzw. keine Schriftdatei.
    BadImage,
    /// Inzwischen geändert, schon gesetzt oder schon vorhanden.
    Conflict,
    /// Die Speicherkarte ist voll; es hat sich nichts geändert.
    Full,
    Io(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::NotFound => f.write_str("nicht gefunden"),
            StoreError::BadName => f.write_str("ungültiger Name"),
            StoreError::TooLarge => f.write_str("zu groß"),
            StoreError::BadImage => f.write_str("Datei nicht lesbar oder falsches Format"),
            StoreError::Conflict => f.write_str("inzwischen geändert"),
            StoreError::Full => f.write_str("Speicherkarte voll"),
            StoreError::Io(why) => write!(f, "Speichern oder Lesen gescheitert: {why}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<io::Error> for StoreError {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::NotFound {
            StoreError::NotFound
        } else if fs::is_full(&e) {
            StoreError::Full
        } else {
            StoreError::Io(e.to_string())
        }
    }
}

/// `state.json`: was nach einem Neustart noch gelten muss.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub version: u32,
    /// Hash des Bilds, das am Panel steht.
    #[serde(default)]
    pub frame: Option<String>,
    /// Ob es nur zu Hause zu sehen sein darf. Fehlt: unbekannt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private: Option<bool>,
    #[serde(default)]
    pub mode: Option<PanelMode>,
    #[serde(default)]
    pub last_full: Option<jiff::Timestamp>,
    #[serde(default)]
    pub over: Option<Override>,
    #[serde(default)]
    pub over_set_at: Option<jiff::Timestamp>,
}

impl Default for State {
    fn default() -> Self {
        State {
            version: 1,
            frame: None,
            private: None,
            mode: None,
            last_full: None,
            over: None,
            over_set_at: None,
        }
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct AuthFile {
    #[serde(default)]
    password_hash: String,
}

struct Inner {
    dir: PathBuf,
    designs: Designs,
    settings: Doc<Settings>,
    prefs: Doc<Prefs>,
    plan: Doc<Plan>,
    photos: Doc<PhotoBook>,
    pages: Doc<PageBook>,
    media: Doc<MediaMeta>,
    auth: Doc<AuthFile>,
    /// `auth.json` ist da, aber unlesbar.
    auth_broken: bool,
    hass: Doc<HassConfig>,
    state: Doc<State>,
    wear: Doc<Wear>,
    leben: Doc<Leben>,
    /// Betriebssekunden, die noch nicht auf der Karte stehen.
    an_s: std::sync::atomic::AtomicU32,
    panel: Doc<Option<PanelRecord>>,
    diary: diary::Book,
    /// Anlegen und Verschieben von Bildern und Schriften, eins nach dem anderen.
    files: Mutex<()>,
    /// Bilder, zu denen sich kein Vorschaubild rechnen lässt.
    no_thumb: Mutex<std::collections::HashSet<(String, jiff::Timestamp)>>,
    backed_up: Mutex<bool>,
    problems: Vec<crate::Say>,
    /// `photos.json` bzw. `media_meta.json` fehlte beim Öffnen oder war kaputt.
    no_book: bool,
    no_media: bool,
}

/// Klone teilen sich denselben Stand.
#[derive(Clone)]
pub struct Store(Arc<Inner>);

impl Store {
    /// Legt fehlende Ordner an, räumt Reste abgebrochener Schreibvorgänge und
    /// sorgt für mindestens ein Design. Bestehende Dateien ändert erst der
    /// erste Schreibzugriff, vorher werden sie nach `before-rust/` kopiert.
    pub fn open(dir: &Path) -> Result<Store, StoreError> {
        for sub in [
            "designs/history",
            "uploaded_images/thumbs",
            "fonts",
            "trash/thumbs",
            "cache",
        ] {
            std::fs::create_dir_all(dir.join(sub))?;
        }
        for sub in [
            "",
            "designs",
            "uploaded_images",
            "uploaded_images/thumbs",
            "fonts",
            "trash",
            "trash/thumbs",
            "cache",
        ] {
            fs::clean_tmp(&dir.join(sub));
        }

        let mut problems = Vec::new();
        let p = &mut problems;
        let auth_path = dir.join("auth.json");
        // Eine zur Seite gelegte auth.json hieße "kein Passwort" und damit
        // offen für alle. Sie bleibt liegen und sperrt die Anmeldung.
        let auth_broken = match std::fs::read(&auth_path) {
            Ok(b) => serde_json::from_slice::<AuthFile>(&b).is_err(),
            Err(e) => e.kind() != io::ErrorKind::NotFound,
        };
        let auth = if auth_broken {
            p.push(
                crate::say!(de: "auth.json ist beschädigt, Anmelden geht erst wieder, wenn sie gelöscht ist", en: "auth.json is damaged. Signing in only works again once it is deleted"),
            );
            Doc::load(
                dir.join("auth.json.fehlt"),
                fs::SECRET,
                None,
                AuthFile::default(),
                p,
            )
        } else {
            Doc::load(auth_path, fs::SECRET, None, AuthFile::default(), p)
        };
        let public = fs::PUBLIC;
        let prefs_path = dir.join("eink.json");
        // Applies again after a restart, until someone saves something.
        let no_prefs = if !matches!(prefs_path.try_exists(), Ok(false)) || fs::was_set_aside(&prefs_path) { Prefs::unreadable() } else { Prefs::default() };
        let inner = Inner {
            designs: Designs::load(dir, p)?,
            settings: Doc::load(
                dir.join("settings.json"),
                public,
                None,
                Settings::unset(),
                p,
            ),
            prefs: Doc::load(prefs_path, public, Some(1), no_prefs, p),
            plan: Doc::load(
                dir.join("schedule.json"),
                public,
                Some(1),
                Plan::default(),
                p,
            ),
            photos: Doc::load(
                dir.join("photos.json"),
                public,
                Some(1),
                PhotoBook::default(),
                p,
            ),
            pages: Doc::load(
                dir.join("pages.json"),
                public,
                Some(1),
                PageBook::default(),
                p,
            ),
            media: Doc::load(
                dir.join("media_meta.json"),
                public,
                None,
                MediaMeta::default(),
                p,
            ),
            auth,
            auth_broken,
            hass: Doc::load(
                dir.join("hass.json"),
                fs::SECRET,
                None,
                HassConfig::default(),
                p,
            ),
            state: Doc::load(dir.join("state.json"), public, Some(1), State::default(), p),
            wear: Doc::load(dir.join("wear.json"), public, Some(1), Wear::default(), p),
            leben: Doc::load(dir.join("leben.json"), public, Some(1), Leben::default(), p),
            an_s: 0.into(),
            panel: Doc::load(dir.join("panel.json"), public, Some(1), None, p),
            diary: diary::Book::load(dir, p),
            files: Mutex::new(()),
            no_thumb: Mutex::default(),
            backed_up: Mutex::new(dir.join(BACKUP).is_dir()),
            dir: dir.to_path_buf(),
            problems,
            no_book: !dir.join("photos.json").exists(),
            no_media: !dir.join("media_meta.json").exists(),
        };
        let store = Store(Arc::new(inner));
        store.ensure_design()?;
        if let Some(new) = sync::kept_people(&store.prefs()) {
            // Bleibt es ungeschrieben, kommt es beim nächsten Start wieder dran.
            let _ = store.edit_prefs(|p| *p = new);
        }
        Ok(store)
    }

    pub fn dir(&self) -> &Path {
        &self.0.dir
    }

    /// Was beim Öffnen auffiel, deutsch, für die Statusanzeige.
    pub fn problems(&self) -> &[crate::Say] {
        &self.0.problems
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.dir.join(name)
    }

    /// Kopiert einmalig alle JSON-Dateien der Go-Version. Jeder Schreibzugriff
    /// ruft das zuerst auf; ohne Sicherung wird nicht geschrieben.
    fn before_write(&self) -> Result<(), StoreError> {
        let mut done = self
            .0
            .backed_up
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if *done {
            return Ok(());
        }
        let tmp = self.path("before-rust.tmp");
        if tmp.exists() {
            std::fs::remove_dir_all(&tmp)?;
        }
        std::fs::create_dir_all(tmp.join("designs"))?;
        let designs = std::fs::read_dir(self.path("designs"))?
            .flatten()
            .filter(|e| e.path().is_file())
            .filter_map(|e| Some(format!("designs/{}", e.file_name().to_str()?)));
        for name in GO_FILES.map(String::from).into_iter().chain(designs) {
            let from = self.path(&name);
            if from.is_file() {
                std::fs::copy(&from, tmp.join(&name))?;
                std::fs::File::open(tmp.join(&name))?.sync_all()?;
            }
        }
        fs::sync_dir(&tmp.join("designs/x"));
        std::fs::rename(&tmp, self.path(BACKUP))?;
        fs::sync_dir(&tmp);
        *done = true;
        Ok(())
    }

    fn edit<T: Clone + PartialEq + Serialize + serde::de::DeserializeOwned, R>(
        &self,
        doc: &Doc<T>,
        f: impl FnOnce(&mut T) -> Result<R, StoreError>,
    ) -> Result<(T, R), StoreError> {
        self.before_write()?;
        doc.edit(f)
    }

    // --- Einstellungen ---

    /// Mit Vorgaben für alles, was fehlt oder unbrauchbar ist.
    pub fn settings(&self) -> Settings {
        self.0.settings.get().with_defaults()
    }

    /// Wie gespeichert: leere Felder hat noch niemand eingestellt.
    pub fn raw_settings(&self) -> Settings {
        self.0.settings.get()
    }

    pub fn edit_settings(&self, f: impl FnOnce(&mut Settings)) -> Result<Settings, StoreError> {
        let (saved, ()) = self.edit(&self.0.settings, |raw| {
            let mut s = raw.clone().with_defaults();
            f(&mut s);
            *raw = s.with_defaults().without_defaults(raw);
            Ok(())
        })?;
        Ok(saved.with_defaults())
    }

    pub fn prefs(&self) -> Prefs {
        self.0.prefs.get()
    }

    pub fn edit_prefs(&self, f: impl FnOnce(&mut Prefs)) -> Result<Prefs, StoreError> {
        Ok(self
            .edit(&self.0.prefs, |p| {
                f(p);
                Ok(())
            })?
            .0)
    }

    /// Wie [`Store::edit_prefs`]. Lehnt `f` ab, bleibt alles, wie es ist; auch
    /// eine fehlende Datei entsteht dann nicht.
    pub fn try_edit_prefs<E>(&self, f: impl FnOnce(&mut Prefs) -> Result<(), E>) -> Result<Result<Prefs, E>, StoreError> {
        refusable(|no| Ok(self.edit(&self.0.prefs, |p| f(p).map_err(|e| no.put(e)))?.0))
    }

    /// bcrypt-Hash des Passworts. Ist `auth.json` beschädigt, kommt ein Wert,
    /// zu dem kein Passwort passt.
    pub fn auth_hash(&self) -> Option<String> {
        if self.0.auth_broken {
            return Some("!".into());
        }
        Some(self.0.auth.get().password_hash).filter(|h| !h.is_empty())
    }

    /// `only_if_unset`: [`StoreError::Conflict`], wenn schon eins gesetzt ist.
    /// Prüfen und Schreiben sind ein Schritt.
    pub fn set_auth_hash(&self, hash: &str, only_if_unset: bool) -> Result<(), StoreError> {
        if self.0.auth_broken {
            return Err(StoreError::Conflict);
        }
        self.edit(&self.0.auth, |a| {
            if only_if_unset && !a.password_hash.is_empty() {
                return Err(StoreError::Conflict);
            }
            a.password_hash = hash.into();
            Ok(())
        })
        .map(drop)
    }

    /// `None`, solange weder Adresse noch Token hinterlegt ist. Ob beides da
    /// ist, sagt [`HassConfig::configured`].
    pub fn hass(&self) -> Option<HassConfig> {
        Some(self.0.hass.get()).filter(|h| *h != HassConfig::default())
    }

    pub fn set_hass(&self, c: &HassConfig) -> Result<(), StoreError> {
        self.edit(&self.0.hass, |h| {
            h.clone_from(c);
            Ok(())
        })
        .map(drop)
    }

    // --- Planung ---

    /// Plan und Kennung seines Stands.
    pub fn plan(&self) -> (Plan, String) {
        let plan = self.0.plan.get();
        let rev = rev(&plan);
        (plan, rev)
    }

    /// [`StoreError::Conflict`], wenn `rev` nicht mehr der aktuelle Stand ist.
    /// Ergibt die neue Kennung.
    pub fn set_plan(&self, plan: Plan, expected: &str) -> Result<String, StoreError> {
        let (saved, ()) = self.edit(&self.0.plan, |p| {
            if rev(p) != expected {
                return Err(StoreError::Conflict);
            }
            self.keep_plan(p, &plan)?;
            *p = plan;
            p.version = 1;
            Ok(())
        })?;
        Ok(rev(&saved))
    }

    // --- Zustand und Verschleiß ---

    pub fn state(&self) -> State {
        self.0.state.get()
    }

    /// `frame` ist das Bild, das jetzt am Panel steht; `None` lässt das
    /// gespeicherte unberührt.
    pub fn set_state(&self, s: &State, frame: Option<&Frame>) -> Result<(), StoreError> {
        self.before_write()?;
        if let Some(frame) = frame {
            let png = frame.to_png(Look::Nominal);
            fs::write_atomic(&self.path("last_frame.bin"), &png, fs::PUBLIC)?;
        }
        self.edit(&self.0.state, |old| {
            old.clone_from(s);
            Ok(())
        })
        .map(drop)
    }

    /// Bild aus [`Store::set_state`], sofern es zu `state.json` passt.
    pub fn last_frame(&self) -> Option<Frame> {
        let frame = Frame::from_png(&std::fs::read(self.path("last_frame.bin")).ok()?)?;
        (self.state().frame? == frame.hash().to_string()).then_some(frame)
    }

    /// Zuletzt erkanntes oder bestätigtes Display.
    pub fn panel_record(&self) -> Option<PanelRecord> {
        self.0.panel.get()
    }

    pub fn set_panel_record(&self, r: &PanelRecord) -> Result<(), StoreError> {
        self.edit(&self.0.panel, |old| {
            *old = Some(r.clone());
            Ok(())
        })
        .map(drop)
    }

    pub fn wear(&self) -> Wear {
        self.0.wear.get()
    }

    pub fn set_wear(&self, w: &Wear) -> Result<(), StoreError> {
        self.edit(&self.0.wear, |old| {
            self.count("panel_full", w.totals.whole().saturating_sub(old.totals.whole()));
            self.count("panel_partial", w.totals.partial.saturating_sub(old.totals.partial));
            old.clone_from(w);
            Ok(())
        })?;
        if !leer(w) && !self.0.leben.read(|l| l.gezaehlt) {
            self.edit_leben(|l| {
                l.gezaehlt = true;
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Frühere Zählung zurück, ohne sie im Tagebuch noch einmal zu zählen.
    pub fn restore_wear(&self, w: &Wear) -> Result<(), StoreError> {
        self.edit(&self.0.wear, |old| {
            old.clone_from(w);
            Ok(())
        })
        .map(drop)
    }

    // --- Lebensdauer über Speicherkarten hinweg ---

    /// Samt den Sekunden, die noch nicht auf der Karte stehen.
    pub fn leben(&self) -> Leben {
        let mut l = self.0.leben.get();
        l.sekunden += u64::from(self.0.an_s.load(Relaxed));
        l
    }

    pub fn frueher(&self) -> Frueher {
        self.0.leben.read(|l| l.frueher)
    }

    /// Ändert und schreibt, dabei auch die aufgelaufenen Sekunden.
    pub fn edit_leben<R>(&self, f: impl FnOnce(&mut Leben) -> Result<R, StoreError>) -> Result<R, StoreError> {
        let offen = self.0.an_s.swap(0, Relaxed);
        let r = self.edit(&self.0.leben, |l| {
            l.version = 1;
            l.sekunden = l.sekunden.saturating_add(offen.into());
            f(l)
        });
        if r.is_err() {
            self.0.an_s.fetch_add(offen, Relaxed);
        }
        r.map(|(_, out)| out)
    }

    /// Einmal beim Start des Programms.
    pub fn leben_start(&self) -> Result<(), StoreError> {
        let (w, serie) = (self.wear(), neue_serie()?);
        // Eine nur gerade unlesbare Zählung ist nicht verloren.
        if self.0.wear.frozen().is_some() {
            return Ok(());
        }
        self.edit_leben(|l| {
            l.start(&w, serie);
            Ok(())
        })
    }

    /// Betriebszeit; auf die Karte kommt sie höchstens alle sechs Stunden.
    pub fn leben_an(&self, sekunden: u64) {
        let n = u32::try_from(sekunden).unwrap_or(0);
        if self.0.an_s.fetch_add(n, Relaxed).saturating_add(n) >= 6 * 3600 {
            self.flush_leben();
        }
    }

    pub fn flush_leben(&self) {
        if self.0.an_s.load(Relaxed) > 0 {
            if let Err(e) = self.edit_leben(|_| Ok(())) {
                log::warn!("leben.json nicht gespeichert: {e:?}");
            }
        }
    }

    // --- Zwischenspeicher der Quellen ---

    pub fn cache_get(&self, k: &SourceKey) -> Option<Fetched> {
        serde_json::from_slice(&std::fs::read(self.cache_path(k)).ok()?).ok()
    }

    /// Wie oft geschrieben wird, entscheidet die Engine.
    pub fn cache_put(&self, k: &SourceKey, f: &Fetched) -> Result<(), StoreError> {
        let bytes = serde_json::to_vec(f).map_err(|e| StoreError::Io(e.to_string()))?;
        Ok(fs::write_atomic(&self.cache_path(k), &bytes, fs::SECRET)?)
    }

    /// Der Name ist ein Hash: Kalenderadressen sind geheim.
    fn cache_path(&self, k: &SourceKey) -> PathBuf {
        let mut h = Fnv::new();
        h.write(&serde_json::to_vec(k).unwrap_or_default());
        self.path("cache").join(format!("{:032x}.json", h.0))
    }
}

/// Trägt die Ablehnung eines Aufrufers an [`Doc::edit`] vorbei nach draußen.
struct No<E>(Option<E>);

impl<E> No<E> {
    fn put(&mut self, e: E) -> StoreError {
        self.0 = Some(e);
        StoreError::Conflict
    }
}

fn refusable<T, E>(run: impl FnOnce(&mut No<E>) -> Result<T, StoreError>) -> Result<Result<T, E>, StoreError> {
    let mut no = No(None);
    let done = run(&mut no);
    match no.0 {
        Some(e) => Ok(Err(e)),
        None => done.map(Ok),
    }
}

fn rev(plan: &Plan) -> String {
    let mut h = Fnv::new();
    h.write(&serde_json::to_vec(plan).unwrap_or_default());
    format!("{:016x}", (h.0 >> 64) as u64 ^ h.0 as u64)
}

/// Dateiname ohne Pfad, Regeln wie `sanitize` in Go.
fn safe_name(name: &str) -> Result<&str, StoreError> {
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && !name.contains("..")
        && name.len() <= 200
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.() ".contains(c));
    if ok {
        Ok(name)
    } else {
        Err(StoreError::BadName)
    }
}

/// Kennzeichen einer neuen Zählung, 32 Hexziffern.
pub fn neue_serie() -> io::Result<String> {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}

fn random_hex6() -> io::Result<String> {
    use std::io::Read;
    let mut b = [0u8; 3];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}
