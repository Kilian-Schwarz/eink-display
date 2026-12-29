//! Stöbern beim anderen Rahmen und einzelne Fotos holen. Was zu sehen ist,
//! entscheidet bei jeder Nachricht neu der Rahmen, dem die Fotos gehören.

use std::path::PathBuf;
use std::time::Duration;

use eink_core::{valid_page_id, valid_photo_name, DeviceId, PeerError, PhotoExtra, ShelfEntry, ShelfPhoto, ShelfState, LACKS, MAX_SHELF_ENTRIES, MAX_SHELF_NAME, MAX_SHELF_PARTS, PARTS, SHELF_IMAGES, SHELF_PAGE};

use crate::blob::{valid_sha, Blobs};
use crate::crypto::{base64, unbase64};
use crate::node::{Fail, Node, PeerLink, CALL, RESERVE};
use crate::wire::{PeerMsg, PeerReply, CHUNK};

pub const PHOTOS: &str = "photos";
pub const PAGES: &str = "pages";
pub const ALBUMS: &str = "albums";
pub const PLAN: &str = "plan";
/// Davor die Kennung: die Fotos eines Albums.
pub const ALBUM: &str = "album:";
/// Einträge je Nachricht.
const ENTRIES: usize = 100;
/// Eine Seite samt Fotos und Schriften.
const MAX_PAGE: u64 = 32 << 20;
/// Mehr nimmt kein Rahmen als Foto an.
const MAX_PHOTO: u64 = 10 << 20;
/// Ein Vorschaubild und alle einer Antwort zusammen.
const MAX_THUMB: usize = 400 << 10;
const MAX_THUMBS: usize = 512 << 10;
/// So viele Fotos glaubt ein Rahmen dem anderen.
const MAX_TOTAL: u32 = 100_000;
/// Davor sitzt jemand und wartet.
const ASK: Duration = Duration::from_secs(15);

/// Ein Foto des anderen, wie er es beschreibt.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    pub sha256: String,
    pub size: u64,
    pub extra: PhotoExtra,
}

pub(crate) fn state(said: Option<bool>) -> ShelfState {
    match said {
        Some(true) => ShelfState::Open,
        Some(false) => ShelfState::Closed,
        None => ShelfState::NeedsUpdate,
    }
}

fn error(e: Fail) -> PeerError {
    match e {
        Fail::Closed => PeerError::Closed,
        Fail::NeedsUpdate => PeerError::NeedsUpdate,
        Fail::NoSpace => PeerError::NoSpace,
        Fail::Busy => PeerError::Busy,
        Fail::Gone => PeerError::NotFound,
        Fail::Unknown => PeerError::Unknown,
        Fail::Io => PeerError::Io,
        _ => PeerError::Unreachable,
    }
}

/// Eine Kennung dieser Art, wie der andere sie nennen darf.
pub fn valid_id(what: &str, id: &str) -> bool {
    match what {
        PHOTOS => valid_photo_name(id) && !eink_core::is_bundled(id),
        PAGES => valid_page_id(id),
        ALBUMS => eink_core::valid_album_id(id),
        w if w.starts_with(ALBUM) => valid_id(PHOTOS, id),
        _ => false,
    }
}

fn most(what: &str) -> u64 {
    match what {
        PAGES => MAX_PAGE,
        ALBUMS => MAX_PHOTO * MAX_TOTAL as u64,
        _ => MAX_PHOTO,
    }
}

fn plain(s: &str, most: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(most).collect()
}

/// Ein fremder Eintrag ohne alles, was er nicht sein darf. Ob Zeiten und Takt
/// stimmen, prüft erst, wer den Plan kennt.
fn sane(mut e: ShelfEntry) -> Option<ShelfEntry> {
    if e.id.len() > MAX_SHELF_NAME || e.parts.is_empty() || e.parts.len() > MAX_SHELF_PARTS || e.every_minutes.is_none() && e.parts.len() > 1 {
        return None;
    }
    e.name = plain(&e.name, 80);
    e.when.weekdays.truncate(7);
    for p in &mut e.parts {
        let id_ok = match p.kind.as_str() {
            _ if p.lacks.is_some() => LACKS.contains(&p.lacks.as_deref()?),
            "page" => valid_page_id(&p.id) && !p.id.starts_with(eink_core::OWN_TEMPLATE),
            "photo" => valid_id(PHOTOS, &p.id),
            "album" => valid_id(ALBUMS, &p.id),
            "all" => p.id.is_empty(),
            _ => false,
        };
        if !id_ok || !PARTS.contains(&p.kind.as_str()) {
            return None;
        }
        if p.lacks.is_some() {
            p.id.clear();
        }
        p.title = plain(&p.title, 200);
        p.size = p.size.min(most(ALBUMS));
        p.count = p.count.min(MAX_TOTAL);
        p.gaps.retain(|g| eink_core::GAPS.contains(&g.as_str()));
        p.gaps.truncate(eink_core::GAPS.len());
    }
    Some(e)
}

fn is_picture(b: &[u8]) -> bool {
    b.starts_with(b"\x89PNG\r\n\x1a\n") || b.starts_with(&[0xff, 0xd8, 0xff])
}

impl Node {
    pub(crate) fn may_look(&self) -> bool {
        self.host.may_look() == Some(true)
    }

    // --- Der Rahmen, dem die Fotos gehören ---

    pub(crate) fn answer_shelf(&self, ready: bool, msg: PeerMsg) -> PeerReply {
        let no = |code: &str| PeerReply::Refused { code: code.into() };
        let (PeerMsg::Look { what, .. } | PeerMsg::Peek { what, .. } | PeerMsg::Open { what, .. } | PeerMsg::Piece { what, .. }) = &msg else {
            return no("bad_message");
        };
        let looks = matches!(msg, PeerMsg::Look { .. });
        let pages = match what.as_str() {
            PHOTOS => false,
            PAGES => true,
            ALBUMS | PLAN if looks => false,
            w if looks && w.starts_with(ALBUM) => false,
            _ => return no("bad_message"),
        };
        if !ready || !self.may_look() {
            return no("closed");
        }
        match msg {
            PeerMsg::Look { what, page } if what == PLAN => {
                let all = self.host.shelf_plan();
                let more = all.len() > (page as usize).saturating_add(ENTRIES);
                PeerReply::Plan { entries: all.into_iter().skip(page as usize).take(ENTRIES).collect(), more }
            }
            PeerMsg::Look { page, what } => {
                let all = match what.strip_prefix(ALBUM) {
                    Some(id) => self.host.shelf_album(id),
                    None if what == ALBUMS => self.host.shelf_albums(),
                    None if pages => self.host.shelf_pages(),
                    None => self.host.shelf(),
                };
                let total = all.len() as u32;
                let from = (page as usize).saturating_mul(SHELF_PAGE);
                PeerReply::Shelf { list: all.into_iter().skip(from).take(SHELF_PAGE).collect(), total }
            }
            PeerMsg::Peek { ids, .. } => {
                let (mut found, mut size, mut make) = (Vec::new(), 0, true);
                for id in ids.into_iter().take(SHELF_IMAGES) {
                    if pages {
                        let thumb = valid_page_id(&id).then(|| self.host.page_thumb(&id)).flatten();
                        let Some(thumb) = thumb.filter(|t| t.len() <= MAX_THUMB) else { continue };
                        size += thumb.len();
                        if size > MAX_THUMBS {
                            break;
                        }
                        found.push((id, base64(&thumb)));
                        continue;
                    }
                    if self.host.shelf_photo(&id).is_none() {
                        continue;
                    }
                    let mut thumb = self.host.shelf_thumb(&id, false);
                    if thumb.is_none() && make {
                        // Dauert auf dem Pi Sekunden, deshalb eins je Anfrage.
                        make = false;
                        thumb = self.host.shelf_thumb(&id, true);
                    }
                    let Some(thumb) = thumb.filter(|t| t.len() <= MAX_THUMB) else { continue };
                    size += thumb.len();
                    if size > MAX_THUMBS {
                        break;
                    }
                    found.push((id, base64(&thumb)));
                }
                PeerReply::Peeks { found }
            }
            PeerMsg::Open { id, .. } => {
                let Some((path, doc)) = self.shelf_file(pages, &id) else { return no("gone") };
                match (std::fs::metadata(&path), self.blobs.sum(&path)) {
                    (Ok(m), Ok(sha256)) => PeerReply::Opened { sha256, size: m.len(), doc },
                    _ => no("gone"),
                }
            }
            PeerMsg::Piece { id, sha256, offset, .. } => {
                let Some((path, _)) = self.shelf_file(pages, &id) else { return no("gone") };
                // Inzwischen ein anderer Inhalt: Der andere fängt neu an.
                if !self.blobs.sum(&path).is_ok_and(|s| s == sha256) {
                    return no("gone");
                }
                match Blobs::read(&path, offset) {
                    Ok((data, end)) if !data.is_empty() => PeerReply::Blob { data: base64(&data), end },
                    _ => no("gone"),
                }
            }
            _ => no("bad_message"),
        }
    }

    fn shelf_file(&self, pages: bool, id: &str) -> Option<(PathBuf, eink_core::Doc)> {
        if pages {
            return valid_page_id(id).then(|| self.host.shelf_page(id)).flatten().map(|p| (p, eink_core::Doc::Null));
        }
        self.host.shelf_photo(id)
    }

    // --- Der Rahmen, der stöbert ---

    /// Name eines verbundenen Rahmens.
    pub fn peer_name(&self, id: &str) -> Option<String> {
        self.lock().file.peers.iter().find(|p| p.id == id && p.ready).map(|p| p.name.clone())
    }

    fn browse(&self, id: &DeviceId, msg: PeerMsg, link: &mut dyn PeerLink, limit: Duration) -> Result<PeerReply, PeerError> {
        self.call(id, msg, link, limit).map(|r| r.reply).map_err(|e| {
            if e == Fail::Closed {
                self.link(id, |l| l.shelf = Some(ShelfState::Closed));
            }
            error(e)
        })
    }

    /// Eine Seite der Liste, von allem Unsinnigen befreit, und die Gesamtzahl.
    pub fn look(&self, id: &DeviceId, what: &str, page: u32, link: &mut dyn PeerLink) -> Result<(Vec<ShelfPhoto>, u32), PeerError> {
        let PeerReply::Shelf { mut list, total } = self.browse(id, PeerMsg::Look { what: what.into(), page }, link, ASK)? else {
            return Err(PeerError::Io);
        };
        list.truncate(SHELF_PAGE);
        let mut seen = std::collections::HashSet::new();
        list.retain(|p| valid_id(what, &p.id) && (1..=most(what)).contains(&p.size) && seen.insert(p.id.clone()));
        for p in &mut list {
            p.title = p.title.chars().filter(|c| !c.is_control()).take(200).collect();
            p.here = false;
            p.count = if what == ALBUMS { p.count.clamp(1, MAX_TOTAL) } else { 0 };
            p.gaps.retain(|g| what == PAGES && eink_core::GAPS.contains(&g.as_str()));
            p.gaps.dedup();
            p.gaps.truncate(eink_core::GAPS.len());
        }
        let total = total.min(MAX_TOTAL).max(list.len() as u32);
        Ok((list, total))
    }

    /// Der Plan des anderen, höchstens [`MAX_SHELF_ENTRIES`] Einträge.
    pub fn look_plan(&self, id: &DeviceId, link: &mut dyn PeerLink) -> Result<Vec<ShelfEntry>, PeerError> {
        let mut out = Vec::new();
        let mut from = 0;
        // Eine Nachricht mehr als nötig, dann ist auch bei einem Rahmen Schluss, der immer „mehr“ sagt.
        for _ in 0..=MAX_SHELF_ENTRIES / ENTRIES {
            let ask = PeerMsg::Look { what: PLAN.into(), page: from };
            let PeerReply::Plan { entries, more } = self.browse(id, ask, link, ASK)? else { return Err(PeerError::Io) };
            from += entries.len().min(ENTRIES) as u32;
            let empty = entries.is_empty();
            out.extend(entries.into_iter().take(ENTRIES).filter_map(sane));
            if !more || empty {
                break;
            }
        }
        out.truncate(MAX_SHELF_ENTRIES);
        Ok(out)
    }

    /// Vorschaubilder; fragt nach, solange noch welche kommen.
    pub fn peek(&self, id: &DeviceId, what: &str, ids: &[String], link: &mut dyn PeerLink) -> Result<Vec<(String, Vec<u8>)>, PeerError> {
        let mut left: Vec<String> = ids.iter().filter(|i| valid_id(what, i)).take(SHELF_IMAGES).cloned().collect();
        let mut out = Vec::new();
        for _ in 0..4 {
            if left.is_empty() {
                break;
            }
            let PeerReply::Peeks { found } = self.browse(id, PeerMsg::Peek { what: what.into(), ids: left.clone() }, link, ASK)? else {
                return Err(PeerError::Io);
            };
            let before = left.len();
            for (name, data) in found.into_iter().take(SHELF_IMAGES) {
                let Some(at) = left.iter().position(|l| *l == name) else { continue };
                left.swap_remove(at);
                if let Some(b) = unbase64(&data).filter(|b| b.len() <= MAX_THUMB && is_picture(b)) {
                    out.push((name, b));
                }
            }
            if left.len() == before {
                break;
            }
        }
        Ok(out)
    }

    pub fn open_photo(&self, id: &DeviceId, what: &str, photo: &str, link: &mut dyn PeerLink) -> Result<Opened, PeerError> {
        let ask = PeerMsg::Open { what: what.into(), id: photo.into() };
        let PeerReply::Opened { sha256, size, doc } = self.browse(id, ask, link, CALL)? else { return Err(PeerError::Io) };
        if !valid_sha(&sha256) || size == 0 || size > most(what) {
            return Err(PeerError::Io);
        }
        // Unlesbare Angaben kosten nur die Angaben.
        Ok(Opened { sha256, size, extra: serde_json::from_value(doc).unwrap_or_default() })
    }

    /// Holt die Datei in Stücken nach [`crate::Host::part_dir`], nach einem Abriss
    /// dort weiter, wo es aufhörte. `go`: zwischen zwei Stücken gefragt; `None`,
    /// wenn abgebrochen wurde.
    pub fn fetch_photo(
        &self,
        id: &DeviceId,
        what: &str,
        photo: &str,
        o: &Opened,
        link: &mut dyn PeerLink,
        go: &dyn Fn() -> bool,
    ) -> Result<Option<PathBuf>, PeerError> {
        let io = |e: std::io::Error| {
            log::error!("Foto übernehmen: {e}");
            if e.kind() == std::io::ErrorKind::StorageFull { PeerError::NoSpace } else { PeerError::Io }
        };
        // Das Stück und das fertige Foto liegen kurz nebeneinander.
        if self.host.free_bytes() < RESERVE + 2 * o.size {
            return Err(PeerError::NoSpace);
        }
        let mut have = self.blobs.have(&o.sha256, o.size).map_err(io)?;
        // Eine falsche Prüfsumme beginnt von vorn, aber nicht endlos.
        let mut calls = 2 * (o.size / CHUNK as u64 + 2);
        while have < o.size {
            if !go() {
                return Ok(None);
            }
            calls = calls.checked_sub(1).ok_or(PeerError::Io)?;
            let ask = PeerMsg::Piece { what: what.into(), id: photo.into(), sha256: o.sha256.clone(), offset: have };
            let PeerReply::Blob { data, .. } = self.browse(id, ask, link, CALL)? else { return Err(PeerError::Io) };
            let data = unbase64(&data).filter(|d| !d.is_empty() && d.len() <= CHUNK).ok_or(PeerError::Io)?;
            have = self.blobs.append(&o.sha256, o.size, have, &data).map_err(io)?;
        }
        Ok(Some(self.blobs.path(&o.sha256)))
    }

    /// Räumt die geholte Datei weg.
    pub fn drop_part(&self, sha256: &str) {
        if valid_sha(sha256) {
            let _ = std::fs::remove_file(self.blobs.path(sha256));
            self.blobs.forget(sha256);
        }
    }

    /// Prüfsumme einer eigenen Datei.
    pub fn sum(&self, path: &std::path::Path) -> Option<String> {
        self.blobs.sum(path).ok()
    }

    pub fn room(&self) -> u64 {
        self.host.free_bytes().saturating_sub(RESERVE)
    }
}
