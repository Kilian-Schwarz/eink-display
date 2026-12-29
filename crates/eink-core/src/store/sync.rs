//! Inhalte für den Gleichlauf: einzeln lesen und genau so schreiben, wie der
//! andere Rahmen sie hat. Was wann gilt, entscheidet `eink-sync`.

use std::collections::BTreeMap;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use super::doc::Doc as File;
use super::{is_bundled, BUNDLED_ALBUM};
use super::photos::{
    extension, meta_path, move_if_there, put_image, remove_if_there, FONTS, IMAGES, MAX_IMAGE, THUMB, THUMBS,
    TRASH, TRASH_THUMBS,
};
use super::{fs, safe_name, PageBook, Store, StoreError};
use crate::decode::thumbnail;
use crate::intake::decode_small;
use crate::design::{Design, Props};
use crate::frame::Fnv;
use crate::media::{FontMeta, ImageMeta, MediaMeta};
use crate::peer::{Doc, ItemKey, SharedSettings};
use crate::photos::{Album, PhotoBook, PhotoExtra, Trashed};
use crate::plan::Plan;
use crate::settings::{HassConfig, Prefs, Settings};

/// Unbekannte gemeinsame Einstellungen einer neueren Version, in `eink.json`.
const SHARED_EXTRA: &str = "shared_extra";

/// Ein Inhalt dieses Rahmens.
pub struct Local {
    pub doc: Doc,
    pub blob: Option<LocalBlob>,
    /// Stammt aus einer Datei, die beim Start fehlte oder kaputt war. Ein
    /// Vorgabewert darf nie die Fassung des anderen Rahmens verdrängen.
    pub doubt: bool,
}

pub struct LocalBlob {
    pub path: PathBuf,
    pub size: u64,
    pub modified: Timestamp,
}

/// Ein Schreibauftrag.
#[derive(Clone)]
pub struct Put {
    pub key: ItemKey,
    /// `None` löscht.
    pub doc: Option<Doc>,
    /// Fertige Datei auf derselben Karte, sie wird umbenannt.
    pub blob: Option<PathBuf>,
    /// Erwarteter jetziger Stand. Hat ihn inzwischen jemand geändert:
    /// [`StoreError::Conflict`], und nichts wird überschrieben.
    pub was: Option<Option<Doc>>,
    /// Den jetzigen Stand eines Designs vorher in den Verlauf legen.
    pub keep: bool,
}

#[derive(Serialize, Deserialize)]
struct PhotoDoc {
    meta: ImageMeta,
    #[serde(default)]
    extra: PhotoExtra,
    #[serde(default)]
    trashed: Option<TrashNote>,
}

#[derive(Serialize, Deserialize)]
struct TrashNote {
    deleted_at: Timestamp,
    #[serde(default)]
    albums: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct AlbumDoc {
    name: String,
    #[serde(default)]
    photos: Vec<String>,
}

fn to_doc<T: Serialize>(v: &T) -> Doc {
    serde_json::to_value(v).unwrap_or(Doc::Null)
}

fn parse<T: DeserializeOwned>(doc: &Doc) -> Result<T, StoreError> {
    T::deserialize(doc).map_err(|e| StoreError::Io(format!("unverständlicher Inhalt: {e}")))
}

fn newer(doc: &Doc, known: u64) -> Result<(), StoreError> {
    match doc.get("version").and_then(Doc::as_u64) {
        Some(v) if v > known => Err(StoreError::Io("stammt von einer neueren Version".into())),
        _ => Ok(()),
    }
}

fn check(was: &Option<Option<Doc>>, now: Option<&Doc>) -> Result<(), StoreError> {
    match was {
        Some(w) if w.as_ref() != now => Err(StoreError::Conflict),
        _ => Ok(()),
    }
}

/// Zulässige Dateinamen in `dir`. Anders als im Alltag ist ein Lesefehler
/// hier ein Fehler: Sonst sähe er aus wie lauter gelöschte Fotos.
fn list(dir: &Path, extensions: &[&str]) -> Result<Vec<String>, StoreError> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(hard)? {
        let entry = entry.map_err(hard)?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        if safe_name(&name).is_ok()
            && extensions.contains(&extension(&name).as_str())
            && entry.file_type().map_err(hard)?.is_file()
        {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// Auch "nicht gefunden" ist hier ein Fehler der Karte.
fn hard(e: io::Error) -> StoreError {
    StoreError::Io(e.to_string())
}

fn blob_of(path: PathBuf) -> Result<LocalBlob, StoreError> {
    let size = std::fs::metadata(&path).map_err(hard)?.len();
    Ok(LocalBlob { modified: fs::modified(&path), size, path })
}

fn design_doc(d: &Design) -> Doc {
    let mut doc = to_doc(d);
    if let Some(map) = doc.as_object_mut() {
        map.remove("active");
    }
    doc
}

fn album_doc(a: &Album) -> Doc {
    to_doc(&AlbumDoc { name: a.name.clone(), photos: a.photos.clone() })
}

/// Ob es das Vorschaubild gibt, ist Sache jedes Rahmens.
fn photo_doc(mut meta: ImageMeta, extra: PhotoExtra, trashed: Option<TrashNote>) -> Doc {
    meta.has_thumb = true;
    to_doc(&PhotoDoc { meta, extra, trashed })
}

fn shared(s: &Settings, p: &Prefs) -> SharedSettings {
    let extra = p.extra.get(SHARED_EXTRA).and_then(Doc::as_object).cloned();
    SharedSettings {
        refresh_interval: s.refresh_interval,
        refresh_cron: s.refresh_cron.clone(),
        sleep_start: s.sleep_start.clone(),
        sleep_end: s.sleep_end.clone(),
        clock_quiet: p.clock_quiet,
        timezone: p.timezone.clone(),
        place: p.place.clone(),
        holiday_state: p.holiday_state.clone(),
        people: p.people.clone(),
        extra: extra.map_or_else(Props::new, |m| m.into_iter().collect()),
    }
}

/// Eine Version ohne Geburtstage hat die Liste des Partners nur aufgehoben.
/// `None`: nichts zu übernehmen.
pub(super) fn kept_people(p: &Prefs) -> Option<Prefs> {
    let mut kept = p.extra.get(SHARED_EXTRA)?.as_object()?.clone();
    let people = serde_json::from_value(kept.remove("people")?).ok()?;
    let mut p = p.clone();
    p.people = p.people.or(people);
    if kept.is_empty() {
        p.extra.remove(SHARED_EXTRA);
    } else {
        p.extra.insert(SHARED_EXTRA.into(), Doc::Object(kept));
    }
    Some(p)
}

impl Store {
    /// Alle Inhalte, die auf gekoppelten Rahmen gleich sein sollen, außer
    /// `override`. Dateien einer neueren Programmversion fehlen.
    pub fn sync_items(&self) -> Result<BTreeMap<ItemKey, Local>, StoreError> {
        let mut out = BTreeMap::new();
        let mut add = |key: String, doc: Doc, blob: Option<LocalBlob>, doubt: bool| {
            out.insert(key, Local { doc, blob, doubt });
        };

        let designs = self.0.designs.all();
        if !only_untouched(designs.values().map(|i| &*i.design)) {
            for i in designs.values() {
                add(format!("design/{}", i.design.id), design_doc(&i.design), None, false);
            }
            if let Some(id) = self.active_id() {
                add("active".into(), Doc::String(id), None, false);
            }
        }

        fn whole<T: Clone + PartialEq + Serialize + DeserializeOwned>(f: &File<T>) -> Option<(Doc, bool)> {
            f.frozen().is_none().then(|| (to_doc(&f.get()), !f.on_card()))
        }
        if let Some((doc, doubt)) = whole(&self.0.plan) {
            add("plan".into(), doc, None, doubt);
        }
        if let Some((doc, doubt)) = whole(&self.0.pages) {
            add("pages".into(), doc, None, doubt);
        }
        if let Some((doc, doubt)) = whole(&self.0.hass) {
            add("hass".into(), doc, None, doubt);
        }
        if self.0.settings.frozen().is_none() && self.0.prefs.frozen().is_none() {
            let doubt = !self.0.settings.on_card() || !self.0.prefs.on_card();
            add("settings".into(), to_doc(&shared(&self.settings(), &self.prefs())), None, doubt);
        }

        {
            let _guard = self.0.designs.lock();
            for (id, t) in self.sync_templates()? {
                add(format!("template/{id}"), t.map_or(Doc::Null, |t| to_doc(&t)), None, false);
            }
        }

        // Keine halbe Verschiebung in den Papierkorb sehen.
        let _guard = self.lock_files();
        if let Some(why) = self.0.media.frozen().or(self.0.photos.frozen()) {
            return Err(StoreError::Io(why.into()));
        }
        let (media, book) = (self.0.media.get(), self.0.photos.get());
        for name in list(&self.path(IMAGES), &["png", "jpg", "jpeg"])? {
            // Every frame has its own copy of the shipped pictures.
            if is_bundled(&name) {
                continue;
            }
            let (doc, doubt) = self.live_photo(&name, &media, &book);
            add(format!("photo/{name}"), doc, Some(blob_of(self.path(IMAGES).join(&name))?), doubt);
        }
        for name in list(&self.path(TRASH), &["png", "jpg", "jpeg"])? {
            let path = self.path(TRASH).join(&name);
            if is_bundled(&name) || out.contains_key(&format!("photo/{name}")) {
                continue;
            }
            let (doc, doubt) = self.trashed_photo(&name, &book);
            out.insert(format!("photo/{name}"), Local { doc, blob: Some(blob_of(path)?), doubt });
        }
        for a in book.albums.iter().filter(|a| a.id != BUNDLED_ALBUM) {
            let local = Local { doc: album_doc(a), blob: None, doubt: false };
            out.insert(format!("album/{}", a.id), local);
        }
        let fonts = self.fonts();
        for name in list(&self.path(FONTS), &["ttf", "otf"])? {
            let Some(meta) = fonts.iter().find(|f| f.filename == name) else { continue };
            let doubt = self.0.no_media && !media.fonts.iter().any(|f| f.filename == name);
            let blob = Some(blob_of(self.path(FONTS).join(&name))?);
            out.insert(format!("font/{name}"), Local { doc: to_doc(meta), blob, doubt });
        }
        Ok(out)
    }

    fn live_photo(&self, name: &str, media: &MediaMeta, book: &PhotoBook) -> (Doc, bool) {
        let known = media.images.iter().find(|m| m.filename == name).cloned();
        let extra = book.photos.get(name).cloned();
        let doubt = (self.0.no_media && known.is_none()) || (self.0.no_book && extra.is_none());
        let meta = known.unwrap_or_else(|| self.describe(name));
        (photo_doc(meta, extra.unwrap_or_default(), None), doubt)
    }

    fn trashed_photo(&self, name: &str, book: &PhotoBook) -> (Doc, bool) {
        let path = self.path(TRASH).join(name);
        let meta = std::fs::read(meta_path(&path))
            .ok()
            .and_then(|b| serde_json::from_slice::<ImageMeta>(&b).ok());
        let entry = book.trash.iter().find(|t| t.name == name).cloned();
        let doubt = meta.is_none() || (self.0.no_book && entry.is_none());
        let meta = meta.unwrap_or_else(|| ImageMeta {
            filename: name.into(),
            original_name: name.into(),
            uploaded_at: fs::modified(&path),
            size: std::fs::metadata(&path).map_or(0, |m| m.len()),
            width: 0,
            height: 0,
            mime_type: String::new(),
            has_thumb: true,
            extra: Props::new(),
        });
        let (extra, note) = match entry {
            Some(t) => (t.extra, TrashNote { deleted_at: t.deleted_at, albums: t.albums }),
            None => (
                PhotoExtra::default(),
                TrashNote { deleted_at: fs::modified(&path), albums: Vec::new() },
            ),
        };
        (photo_doc(meta, extra, Some(note)), doubt)
    }

    /// Schreibt genau diese Fassungen, der Reihe nach. Je Auftrag kommt zurück,
    /// wie der Inhalt hier danach aussieht. Fotos nebeneinander teilen sich das
    /// Schreiben von `media_meta.json` und `photos.json`.
    pub fn sync_apply(&self, puts: &[Put]) -> Vec<Result<Option<Doc>, StoreError>> {
        let mut out = Vec::with_capacity(puts.len());
        let mut i = 0;
        while i < puts.len() {
            let run = puts[i..].iter().take_while(|p| p.key.starts_with("photo/")).count();
            if run > 0 {
                out.extend(self.apply_photos(&puts[i..i + run]));
                i += run;
            } else {
                out.push(self.apply_one(&puts[i]));
                i += 1;
            }
        }
        out
    }

    fn apply_one(&self, p: &Put) -> Result<Option<Doc>, StoreError> {
        let (kind, name) = p.key.split_once('/').unwrap_or((&p.key, ""));
        if let Some(doc) = &p.doc {
            // Vor der Seite: Reicht der Platz nicht, kommt beides später.
            self.bring_bundled(doc)?;
        }
        match (kind, &p.doc) {
            ("design", _) => self.apply_design(name, p),
            ("album", _) => self.apply_album(name, p),
            ("template", _) => self.apply_template(name, p),
            ("font", _) => self.apply_font(name, p),
            ("active", Some(doc)) => {
                let id: String = parse(doc)?;
                let _guard = self.0.designs.lock();
                check(&p.was, self.active_id().map(Doc::String).as_ref())?;
                self.0.designs.all().values().find(|i| i.design.id == id).ok_or(StoreError::NotFound)?;
                self.set_active(&id)?;
                Ok(Some(Doc::String(id)))
            }
            ("plan", Some(doc)) => {
                newer(doc, 1)?;
                let plan: Plan = parse(doc)?;
                self.keep_plan(&self.0.plan.get(), &plan)?;
                self.apply_whole(&self.0.plan, plan, &p.was)
            }
            ("pages", Some(doc)) => {
                newer(doc, 1)?;
                let pages: PageBook = parse(doc)?;
                self.apply_whole(&self.0.pages, pages, &p.was)
            }
            ("hass", Some(doc)) => {
                let hass: HassConfig = parse(doc)?;
                self.apply_whole(&self.0.hass, hass, &p.was)
            }
            ("settings", Some(doc)) => self.apply_settings(parse(doc)?, &p.was),
            _ => Err(StoreError::BadName),
        }
    }

    fn apply_whole<T: Clone + PartialEq + Serialize + DeserializeOwned>(
        &self,
        file: &File<T>,
        new: T,
        was: &Option<Option<Doc>>,
    ) -> Result<Option<Doc>, StoreError> {
        let (saved, ()) = self.edit(file, |v| {
            check(was, Some(&to_doc(v)))?;
            *v = new;
            Ok(())
        })?;
        Ok(Some(to_doc(&saved)))
    }

    fn apply_settings(&self, new: SharedSettings, was: &Option<Option<Doc>>) -> Result<Option<Doc>, StoreError> {
        if let Some(why) = self.0.settings.frozen().or(self.0.prefs.frozen()) {
            return Err(StoreError::Io(why.into()));
        }
        let (_, prefs) = self.edit(&self.0.settings, |raw| {
            let old = raw.clone();
            let mut s = raw.clone().with_defaults();
            let (prefs, ()) = self.0.prefs.edit(|p| {
                check(was, Some(&to_doc(&shared(&s, p))))?;
                p.clock_quiet = new.clock_quiet;
                p.timezone.clone_from(&new.timezone);
                p.place.clone_from(&new.place);
                p.holiday_state.clone_from(&new.holiday_state);
                if new.people.is_some() {
                    p.people.clone_from(&new.people);
                }
                if new.extra.is_empty() {
                    p.extra.remove(SHARED_EXTRA);
                } else {
                    p.extra.insert(SHARED_EXTRA.into(), to_doc(&new.extra));
                }
                Ok(())
            })?;
            s.refresh_interval = new.refresh_interval;
            s.refresh_cron.clone_from(&new.refresh_cron);
            s.sleep_start.clone_from(&new.sleep_start);
            s.sleep_end.clone_from(&new.sleep_end);
            *raw = s.with_defaults().without_defaults(&old);
            Ok(prefs)
        })?;
        let mut own = shared(&self.settings(), &prefs);
        // Der Partner kennt die Liste nicht: Der Abgleich hält sie so für eine
        // eigene Änderung und schickt sie ihm.
        if new.people.is_none() {
            own.people = None;
        }
        Ok(Some(to_doc(&own)))
    }

    fn apply_design(&self, id: &str, p: &Put) -> Result<Option<Doc>, StoreError> {
        let _guard = self.0.designs.lock();
        let all = self.0.designs.all();
        let old = all.iter().find(|(_, i)| i.design.id == id);
        check(&p.was, old.map(|(_, i)| design_doc(&i.design)).as_ref())?;
        let Some(doc) = &p.doc else {
            if old.is_some() {
                self.delete_locked(id)?;
            }
            return Ok(None);
        };
        newer(doc, 2)?;
        let bytes = serde_json::to_vec(doc).map_err(|e| StoreError::Io(e.to_string()))?;
        let mut new = Design::from_json(&bytes, id).map_err(|e| StoreError::Io(e.to_string()))?;
        if new.id != id || id.is_empty() {
            return Err(StoreError::BadName);
        }
        let name = match old {
            Some((name, _)) => name.clone(),
            // Kennungen alter Dateien können beliebig aussehen.
            None if safe_name(id).is_ok() && !all.contains_key(id) => id.into(),
            None => {
                let mut h = Fnv::new();
                h.write(id.as_bytes());
                format!("design_{:032x}", h.0)
            }
        };
        if let Some((_, i)) = old {
            new.active = i.design.active;
            if p.keep && *i.design != new {
                self.keep_design(&i.design, Timestamp::now().max(i.design.updated_at.unwrap_or_default()))?;
            }
        }
        // Mehrere aktive Designs entschiede sonst das Änderungsdatum.
        if let Some(active) = self.active_id() {
            self.set_active(&active)?;
        }
        self.put(&name, new.clone())?;
        if only_untouched(all.values().map(|i| &*i.design)) && id != "design_default" {
            self.set_active(id)?;
            self.delete_locked("design_default")?;
        }
        Ok(Some(design_doc(&new)))
    }

    fn apply_template(&self, id: &str, p: &Put) -> Result<Option<Doc>, StoreError> {
        let new = p.doc.as_ref().map(parse::<super::OwnTemplate>).transpose()?;
        let _guard = self.0.designs.lock();
        let now = self.sync_templates()?.into_iter().find(|(i, _)| i == id).map(|(_, t)| t.map_or(Doc::Null, |t| to_doc(&t)));
        check(&p.was, now.as_ref())?;
        self.sync_put_template(id, new.clone())?;
        Ok(new.map(|t| to_doc(&t)))
    }

    /// Mitgelieferte Bilder reisen nicht mit. Verweist ein Inhalt des Partners
    /// auf eins, das hier fehlt, kommt es aus dem Programm.
    pub fn bring_bundled(&self, doc: &Doc) -> Result<(), StoreError> {
        fn walk(d: &Doc, out: &mut Vec<String>, all: &mut bool) {
            match d {
                Doc::String(s) if s == BUNDLED_ALBUM => *all = true,
                Doc::String(s) => {
                    let name = s.rsplit('/').next().unwrap_or(s);
                    if is_bundled(name) {
                        out.push(name.into());
                    }
                }
                Doc::Array(a) => a.iter().for_each(|d| walk(d, out, all)),
                Doc::Object(m) => m.values().for_each(|d| walk(d, out, all)),
                _ => {}
            }
        }
        let (mut names, mut all) = (Vec::new(), false);
        walk(doc, &mut names, &mut all);
        if names.is_empty() && !all {
            return Ok(());
        }
        self.place(Timestamp::now(), true, &|n| all || names.iter().any(|x| x == n)).map(drop)
    }

    fn apply_album(&self, id: &str, p: &Put) -> Result<Option<Doc>, StoreError> {
        let new = p.doc.as_ref().map(parse::<AlbumDoc>).transpose()?;
        if id.is_empty() || id == crate::plan::ALBUM_ALL || crate::Memories::of(id).is_some() {
            return Err(StoreError::BadName);
        }
        self.before_write()?;
        let (book, ()) = self.0.photos.edit(|b| {
            let at = b.albums.iter().position(|a| a.id == id);
            check(&p.was, at.map(|i| album_doc(&b.albums[i])).as_ref())?;
            match (at, new) {
                (Some(i), None) => drop(b.albums.remove(i)),
                (None, None) => {}
                (at, Some(d)) => {
                    let mut seen = std::collections::HashSet::new();
                    let photos = d.photos.into_iter().filter(|n| seen.insert(n.clone())).collect();
                    let album = Album { id: id.into(), name: d.name, photos };
                    match at {
                        Some(i) => b.albums[i] = album,
                        None => b.albums.push(album),
                    }
                }
            }
            Ok(())
        })?;
        Ok(book.albums.iter().find(|a| a.id == id).map(album_doc))
    }

    fn apply_font(&self, name: &str, p: &Put) -> Result<Option<Doc>, StoreError> {
        if !["ttf", "otf"].contains(&extension(safe_name(name)?).as_str()) {
            return Err(StoreError::BadName);
        }
        self.before_write()?;
        let _guard = self.lock_files();
        let path = self.path(FONTS).join(name);
        let Some(doc) = &p.doc else {
            remove_if_there(&path);
            fs::sync_dir(&path);
            self.edit_media(|m| m.fonts.retain(|f| f.filename != name))?;
            return Ok(None);
        };
        let meta: FontMeta = parse(doc)?;
        if meta.filename != name {
            return Err(StoreError::BadName);
        }
        place(p.blob.as_deref(), &path)?;
        self.edit_media(|m| {
            m.fonts.retain(|f| f.filename != name);
            m.fonts.push(meta.clone());
        })?;
        Ok(Some(to_doc(&meta)))
    }

    fn apply_photos(&self, puts: &[Put]) -> Vec<Result<Option<Doc>, StoreError>> {
        if let Err(e) = self.before_write() {
            return puts.iter().map(|_| Err(e.clone())).collect();
        }
        // Dekodieren dauert auf kleinen Geräten Sekunden, also vor der Sperre.
        let thumbs: Vec<_> = puts.iter().map(|p| p.blob.as_deref().filter(|b| b.exists()).map(make_thumb).transpose()).collect();
        let _guard = self.lock_files();
        let (media, book) = (self.0.media.get(), self.0.photos.get());
        let mut out: Vec<Result<Option<Doc>, StoreError>> = puts
            .iter()
            .zip(thumbs)
            .map(|(p, thumb)| self.place_photo(p, thumb?.flatten(), &media, &book))
            .collect();

        let done: Vec<(usize, String, Option<PhotoDoc>)> = puts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let doc = out[i].as_ref().ok()?;
                let name = p.key.strip_prefix("photo/")?.to_string();
                Some((i, name, doc.as_ref().and_then(|d| parse(d).ok())))
            })
            .collect();
        let mut late = Vec::new();
        let new_extras = done
            .iter()
            .filter_map(|(_, name, d)| Some((name.clone(), d.as_ref()?.extra.clone())))
            .collect();
        let saved = self
            .keep_extras(&book.photos, &new_extras)
            .and_then(|()| self.edit_media(|m| {
                for (_, name, doc) in &done {
                    match doc {
                        Some(d) if d.trashed.is_none() => put_image(m, d.meta.clone()),
                        _ => m.images.retain(|i| &i.filename != name),
                    }
                }
            }))
            .and_then(|()| {
                self.edit_book(|b| {
                    for (i, name, doc) in &done {
                        // Bildunterschrift und Ausschnitt ändern sich ohne die Dateisperre.
                        if puts[*i].was.is_some() && b.photos.get(name) != book.photos.get(name) {
                            late.push(*i);
                            continue;
                        }
                        b.photos.remove(name);
                        b.trash.retain(|t| &t.name != name);
                        let Some(d) = doc else { continue };
                        match &d.trashed {
                            Some(t) => b.trash.push(Trashed {
                                name: name.clone(),
                                deleted_at: t.deleted_at,
                                extra: d.extra.clone(),
                                albums: t.albums.clone(),
                            }),
                            // Nach einem Verlust von photos.json heißt ein
                            // Eintrag: Diese Angaben sind verlässlich.
                            None if d.extra != PhotoExtra::default() || self.0.no_book => {
                                b.photos.insert(name.clone(), d.extra.clone());
                            }
                            None => {}
                        }
                    }
                })
            });
        for (i, name, doc) in &done {
            let trash = self.path(TRASH).join(name);
            match &saved {
                Err(e) => out[*i] = Err(e.clone()),
                Ok(()) if late.contains(i) => out[*i] = Err(StoreError::Conflict),
                Ok(()) if doc.as_ref().is_none_or(|d| d.trashed.is_none()) => {
                    remove_if_there(&meta_path(&trash));
                }
                Ok(()) => {}
            }
        }
        out
    }

    /// Bringt die Dateien eines Fotos an ihren Ort.
    fn place_photo(
        &self,
        p: &Put,
        thumb: Option<Vec<u8>>,
        media: &MediaMeta,
        book: &PhotoBook,
    ) -> Result<Option<Doc>, StoreError> {
        let name = safe_name(p.key.strip_prefix("photo/").unwrap_or_default())?;
        if !["png", "jpg", "jpeg"].contains(&extension(name).as_str()) {
            return Err(StoreError::BadName);
        }
        let (live, trash) = (self.path(IMAGES).join(name), self.path(TRASH).join(name));
        let (live_thumb, trash_thumb) =
            (self.path(THUMBS).join(name), self.path(TRASH_THUMBS).join(name));
        let now = if live.is_file() {
            Some(self.live_photo(name, media, book).0)
        } else if trash.is_file() {
            Some(self.trashed_photo(name, book).0)
        } else {
            None
        };
        check(&p.was, now.as_ref())?;
        let Some(doc) = &p.doc else {
            for path in [&live, &live_thumb, &trash, &trash_thumb] {
                remove_if_there(path);
            }
            fs::sync_dir(&live);
            fs::sync_dir(&trash);
            return Ok(None);
        };
        let d: PhotoDoc = parse(doc)?;
        if d.meta.filename != name {
            return Err(StoreError::BadName);
        }
        let (to, to_thumb, from, from_thumb) = match d.trashed {
            None => (&live, &live_thumb, &trash, &trash_thumb),
            Some(_) => {
                // Angaben zuerst, wie beim Löschen von Hand.
                fs::write_json(&meta_path(&trash), &d.meta, fs::PUBLIC)?;
                (&trash, &trash_thumb, &live, &live_thumb)
            }
        };
        if p.blob.as_ref().is_some_and(|b| b.exists()) {
            place(p.blob.as_deref(), to)?;
            remove_if_there(from);
            remove_if_there(from_thumb);
            match thumb {
                Some(bytes) => fs::write_atomic(to_thumb, &bytes, fs::PUBLIC)?,
                None => remove_if_there(to_thumb),
            }
        } else if from.is_file() && !to.is_file() {
            std::fs::rename(from, to)?;
            move_if_there(from_thumb, to_thumb);
            fs::sync_dir(to);
            fs::sync_dir(from);
        } else if !to.is_file() {
            return Err(StoreError::NotFound);
        }
        Ok(Some(photo_doc(d.meta, d.extra, d.trashed)))
    }

    /// `sync.json`; `None` = nicht gekoppelt.
    pub fn sync_file(&self) -> Option<Vec<u8>> {
        std::fs::read(self.path("sync.json")).ok()
    }

    /// Enthält Schlüssel, daher nur für den Dienst lesbar. `None` löscht.
    pub fn set_sync_file(&self, bytes: Option<&[u8]>) -> Result<(), StoreError> {
        let path = self.path("sync.json");
        match bytes {
            Some(b) => Ok(fs::write_atomic(&path, b, fs::SECRET)?),
            None => {
                remove_if_there(&path);
                fs::sync_dir(&path);
                Ok(())
            }
        }
    }
}

/// Nur die leere Seite, die ein neuer Rahmen von selbst anlegt.
fn only_untouched<'a>(mut designs: impl Iterator<Item = &'a Design>) -> bool {
    let first = designs.next();
    designs.next().is_none()
        && first.is_none_or(|d| {
            d.id == "design_default" && d.elements.is_empty() && d.timestamp == "initial"
        })
}

/// Vorschaubild; ein für uns unlesbares Bild bekommt keins.
/// Prüft ein übertragenes Foto wie beim Hochladen: Größe, Format, vollständig
/// lesbar. Was kein Bild ist, kommt nicht in die Sammlung. Nur zu viele Punkte
/// sind erlaubt, solche Fotos gibt es aus älteren Fassungen; sie bleiben ohne Vorschau.
fn make_thumb(path: &Path) -> Result<Option<Vec<u8>>, StoreError> {
    if std::fs::metadata(path)?.len() > MAX_IMAGE as u64 {
        return Err(StoreError::TooLarge);
    }
    match decode_small(&std::fs::read(path)?) {
        Ok(d) => Ok(Some(thumbnail(&d, THUMB))),
        Err(crate::ImageError::TooLarge) => {
            log::warn!("übertragenes Bild ohne Vorschau: zu viele Punkte");
            Ok(None)
        }
        Err(e) => Err(e.into()),
    }
}

fn place(blob: Option<&Path>, to: &Path) -> Result<(), StoreError> {
    match blob {
        Some(from) if from.exists() => {
            std::fs::set_permissions(from, std::fs::Permissions::from_mode(fs::PUBLIC))?;
            std::fs::File::open(from)?.sync_all()?;
            std::fs::rename(from, to)?;
            fs::sync_dir(to);
            Ok(())
        }
        _ if to.is_file() => Ok(()),
        _ => Err(StoreError::NotFound),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Beide Bilder bräuchten entpackt mehr, als der Dienst haben darf.
    #[test]
    fn a_partners_picture_keeps_to_the_memory_limit() {
        let dir = std::env::temp_dir().join(format!("eink-vorschau-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("gross.png");
        let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&big).unwrap()), 5200, 5000);
        e.set_color(png::ColorType::Grayscale);
        e.set_depth(png::BitDepth::One);
        e.write_header().unwrap().write_image_data(&vec![0; 650 * 5000]).unwrap();
        assert!(make_thumb(&big).unwrap().is_some(), "große PNG werden zeilenweise gelesen");
        let bad = dir.join("falsch.png");
        for bytes in [&b"<svg onload=alert(1)>"[..], b"\x89PNG\r\n\x1a\nkaputt"] {
            std::fs::write(&bad, bytes).unwrap();
            assert!(make_thumb(&bad).is_err());
        }
        std::fs::File::create(&bad).unwrap().set_len(MAX_IMAGE as u64 + 1).unwrap();
        assert!(matches!(make_thumb(&bad), Err(StoreError::TooLarge)));
        // Kopf eines progressiven JPEG mit 4800 x 4900 Punkten in voller Farbauflösung.
        let (w, h) = (4800u16.to_be_bytes(), 4900u16.to_be_bytes());
        let jpeg = [&[0xff, 0xd8, 0xff, 0xc2, 0, 17, 8, h[0], h[1], w[0], w[1], 3][..], &[1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0], &[0xff, 0xda, 0, 12, 3, 1, 0, 2, 0, 3, 0, 0, 0, 0, 0xff, 0xd9]].concat();
        assert!(matches!(decode_small(&jpeg), Err(crate::ImageError::TooLarge)), "{:?}", decode_small(&jpeg).err());
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod take_tests {
    use super::*;

    #[test]
    fn a_taken_photo_is_checked_like_an_upload_and_replaces_nothing() {
        let dir = std::env::temp_dir().join(format!("eink-nehmen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let now: Timestamp = "2027-03-01T10:00:00Z".parse().unwrap();
        let file = dir.join("neu");
        let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&file).unwrap()), 40, 30);
        e.set_color(png::ColorType::Grayscale);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&[90; 1200]).unwrap();
        let mut from = PhotoExtra { caption: "Meer".into(), hidden: true, rotate: 45, ..PhotoExtra::default() };
        from.focus = Some(crate::photos::Focus { x: f32::NAN, y: 9.0 });
        let take = |name: &str, path: &Path| store.take_photo(name, path, &from, now);

        for name in ["../a.png", "a/b.png", ".a.png", "a.svg", "a", ""] {
            assert!(take(name, &file).is_err(), "{name}");
        }
        assert_eq!(take("meer-00000001.png", &file), Ok(true));
        assert_eq!(take("meer-00000001.png", &file), Ok(false));
        let extra = store.photos().photos["meer-00000001.png"].clone();
        assert_eq!((extra.caption.as_str(), extra.hidden, extra.rotate, extra.focus), ("Meer", false, 0, None));
        store.trash_image("meer-00000001.png", now).unwrap();
        assert_eq!(take("meer-00000001.png", &file), Ok(true), "aus dem Papierkorb zurück");
        assert!(store.photos().trash.is_empty());

        let bad = dir.join("falsch");
        std::fs::write(&bad, b"<svg onload=alert(1)>").unwrap();
        assert!(take("b.png", &bad).is_err());
        std::fs::File::create(&bad).unwrap().set_len(MAX_IMAGE as u64 + 1).unwrap();
        assert_eq!(take("b.png", &bad), Err(StoreError::TooLarge));
        let names: Vec<String> = store.images().into_iter().map(|m| m.filename).filter(|n| !is_bundled(n)).collect();
        assert_eq!(names, ["meer-00000001.png"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod people_tests {
    use super::*;
    use crate::people::Person;

    fn list() -> Option<Vec<Person>> {
        Some(vec![Person { name: "Mia".into(), day: "05-03".into(), year: None, kind: Default::default() }])
    }

    fn settings(people: Option<Vec<Person>>) -> SharedSettings {
        SharedSettings { people, ..shared(&Settings::unset().with_defaults(), &Prefs::default()) }
    }

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("eink-personen-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Dir(dir)
        }

        fn open(&self) -> Store {
            Store::open(&self.0).unwrap()
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_older_partner_never_empties_the_list_of_people() {
        let tmp = Dir::new("alt");
        let s = tmp.open();
        s.edit_prefs(|p| p.people = list()).unwrap();
        let old = SharedSettings { sleep_start: "22:00".into(), ..settings(None) };
        let own = s.apply_settings(old, &None).unwrap().unwrap();
        assert_eq!(s.prefs().people, list());
        // Weicht vom eigenen Stand ab: Der Abgleich schickt die Liste dem Partner.
        assert_ne!(own, to_doc(&shared(&s.settings(), &s.prefs())));
        // Eine geleerte Liste ist etwas anderes als eine fehlende.
        s.apply_settings(settings(Some(Vec::new())), &None).unwrap();
        assert_eq!(s.prefs().people, Some(Vec::new()));
    }

    #[test]
    fn people_kept_by_the_older_version_are_taken_over() {
        let tmp = Dir::new("neu");
        tmp.open()
            .edit_prefs(|p| {
                let kept = serde_json::json!({ "people": list(), "neu": 1 });
                p.extra.insert(SHARED_EXTRA.into(), kept);
            })
            .unwrap();
        let p = tmp.open().prefs();
        assert_eq!(p.people, list());
        assert_eq!(p.extra[SHARED_EXTRA], serde_json::json!({ "neu": 1 }));
    }
}
