//! Ein Album oder einen Eintrag im Plan übernehmen. Erst kommen alle Fotos und
//! Seiten, dann in einem Schritt das Album, zuletzt der Eintrag. Bis dahin
//! bleiben eigene Alben und der eigene Plan, wie sie sind.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::MutexGuard;

use eink_core::{
    say, Album, Entry, PeerError, Plan, Playlist, ShelfEntry, ShelfPhoto, Show, StoreError, Take, TakeState, ALBUM_ALL, MAX_ALBUM, SHELF_PAGE,
};
use eink_sync::{PeerLink, ALBUM, ALBUMS, PLAN};
use eink_web::pages::{self, Taken};

use crate::peers::Sync;
use crate::take::{broken, Job, Step};

#[cfg(test)]
#[path = "take_plan_tests.rs"]
mod tests;

/// So viele Einträge und Abfolgen nimmt ein Plan, wie beim Speichern von Hand.
const MOST: (usize, usize) = (500, 100);

#[derive(Default)]
pub(crate) struct Goal {
    /// Was der Mensch angetippt hat: Album oder Kennzeichen eines Eintrags.
    pub(crate) wish: String,
    pub(crate) ready: bool,
    albums: Vec<Want>,
    entry: Option<ShelfEntry>,
    /// Unter welchem Namen jedes Stück hier liegt.
    pub(crate) got: BTreeMap<Step, String>,
    /// Neu angelegt.
    pub(crate) photos: Vec<String>,
    made_albums: Vec<String>,
    made_list: Option<String>,
    made_entry: Option<String>,
}

/// Ein Album, das hier entstehen soll.
struct Want {
    id: String,
    name: String,
    photos: Vec<String>,
}

impl Goal {
    pub(crate) fn new(wish: &str) -> Self {
        Goal { wish: wish.into(), ..Goal::default() }
    }
}

/// Zeiten, Tage und Takt, wie sie auch hier gespeichert werden dürften?
fn sound(e: &ShelfEntry) -> bool {
    let item = || Show::Photo { name: "x".into() };
    let lists = e.every_minutes.map(|every_minutes| Playlist { id: "p".into(), name: "p".into(), every_minutes, order: e.order, items: vec![item()] });
    let show = if lists.is_some() { Show::Playlist { id: "p".into() } } else { item() };
    let entry = Entry { id: "e".into(), name: "e".into(), enabled: true, show, when: e.when.clone() };
    eink_schedule::validate(&Plan { playlists: lists.into_iter().collect(), entries: vec![entry], ..Plan::default() }).is_ok()
}

/// Ändert sich mit allem, was am Eintrag zu sehen war.
fn mark(e: &ShelfEntry) -> String {
    let mut h = std::hash::DefaultHasher::new();
    serde_json::to_string(e).unwrap_or_default().hash(&mut h);
    format!("{:016x}", h.finish())
}

fn free_id(kind: &str, wish: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut h = std::hash::DefaultHasher::new();
    (wish, jiff::Timestamp::now().as_nanosecond()).hash(&mut h);
    let base = h.finish();
    (0..).map(|n| format!("{kind}-{:08x}", base.wrapping_add(n) as u32)).find(|i| !taken(i)).unwrap_or_default()
}

fn free_name(name: &str, taken: &[String]) -> String {
    let base: String = name.trim().chars().take(70).collect();
    let base = if base.is_empty() { say!(de: "Album", en: "Album").get(eink_core::text::spoken()).to_string() } else { base };
    if !taken.contains(&base) {
        return base;
    }
    (2..).map(|n| format!("{base} ({n})")).find(|n| !taken.contains(n)).unwrap_or(base)
}

impl Sync {
    /// Der Plan des anderen, brauchbare Einträge, je mit einem Kennzeichen statt
    /// der fremden Kennung.
    pub(crate) fn foreign_plan(&self, peer: &str, link: &mut dyn PeerLink) -> Result<Vec<ShelfEntry>, PeerError> {
        let mut seen = HashSet::new();
        let mut out = self.node().look_plan(&peer.to_string(), link)?;
        out.retain(|e| sound(e) && seen.insert(e.id.clone()));
        for e in out.iter_mut().filter(|e| !e.id.is_empty()) {
            e.id = mark(e);
        }
        Ok(out)
    }

    /// Die Fotos eines fremden Albums und wie viele über [`MAX_ALBUM`] hinausgehen.
    fn foreign_album(&self, peer: &str, id: &str, link: &mut dyn PeerLink) -> Result<(Vec<ShelfPhoto>, u32), PeerError> {
        let (mut out, mut seen, mut over) = (Vec::new(), HashSet::new(), 0);
        for page in 0..MAX_ALBUM.div_ceil(SHELF_PAGE) as u32 {
            let (list, total) = self.node().look(&peer.to_string(), &format!("{ALBUM}{id}"), page, link)?;
            let empty = list.is_empty();
            over = total.saturating_sub(MAX_ALBUM as u32);
            out.extend(list.into_iter().filter(|p| seen.insert(p.id.clone())));
            if empty || page + 1 >= total.div_ceil(SHELF_PAGE as u32) || self.takes.stopping() {
                break;
            }
        }
        Ok((out, if seen.len() >= MAX_ALBUM { over } else { 0 }))
    }

    /// Sucht zusammen, was es braucht, und prüft den Platz für alles.
    pub(crate) fn prepare(&self, peer: &str, wish: &str) -> Result<(), PeerError> {
        let mut link = self.link();
        let what = self.takes.lock().take.what.clone();
        let mut wanted: Vec<(String, String)> = Vec::new();
        let (mut steps, mut bytes, mut lacks) = (BTreeSet::new(), 0, 0);
        let mut entry = None;
        if what == PLAN {
            let e = self.foreign_plan(peer, &mut link)?.into_iter().find(|e| e.id == wish).ok_or(PeerError::NotFound)?;
            for p in &e.parts {
                match (&p.lacks, p.kind.as_str()) {
                    (Some(_), _) => lacks += 1,
                    (_, "page") => {
                        bytes += if steps.insert(Step::Page(p.id.clone())) { p.size } else { 0 };
                    }
                    (_, "photo") => {
                        let here = self.store().photo_here(&p.id, u64::MAX);
                        bytes += if steps.insert(Step::Photo(p.id.clone())) && !here { p.size } else { 0 };
                    }
                    (_, "album") if !wanted.iter().any(|w| w.0 == p.id) => wanted.push((p.id.clone(), p.title.clone())),
                    _ => {}
                }
            }
            entry = Some(e);
        } else {
            let mut page = 0;
            let name = loop {
                let (list, total) = self.node().look(&peer.to_string(), ALBUMS, page, &mut link)?;
                if let Some(a) = list.iter().find(|a| a.id == wish) {
                    break a.title.clone();
                }
                page += 1;
                if list.is_empty() || page >= total.div_ceil(SHELF_PAGE as u32).min(20) {
                    return Err(PeerError::NotFound);
                }
            };
            wanted.push((wish.into(), name));
        }
        let mut albums = Vec::new();
        for (id, name) in wanted {
            let (photos, over) = self.foreign_album(peer, &id, &mut link)?;
            lacks += over;
            if photos.is_empty() {
                lacks += 1;
                continue;
            }
            for p in &photos {
                let here = self.store().photo_here(&p.id, p.size);
                bytes += if steps.insert(Step::Photo(p.id.clone())) && !here { p.size } else { 0 };
            }
            albums.push(Want { id, name, photos: photos.into_iter().map(|p| p.id).collect() });
        }
        // Beim Abbrechen kann ein Album unvollständig gelesen sein.
        if self.takes.stopping() {
            return Ok(());
        }
        if bytes > self.node().room() {
            return Err(PeerError::NoSpace);
        }
        let mut job = self.takes.lock();
        job.take.total = steps.len() as u32 + lacks;
        (job.take.done, job.take.failed) = (lacks, lacks);
        job.left = steps.into_iter().collect();
        if let Some(g) = &mut job.goal {
            (g.albums, g.entry, g.ready) = (albums, entry, true);
        }
        Ok(())
    }

    /// Alles ist da: erst die Alben, dann der Eintrag.
    pub(crate) fn finish(&self) -> Result<(), PeerError> {
        let mut job = self.takes.lock();
        let job = &mut *job;
        let Some(goal) = &mut job.goal else { return Ok(()) };
        let mut mine: BTreeMap<String, String> = BTreeMap::new();
        let mut made = Vec::new();
        if !goal.albums.is_empty() {
            self.store()
                .edit_photos(|book| {
                    for w in &goal.albums {
                        let photos: Vec<String> = w.photos.iter().filter_map(|p| goal.got.get(&Step::Photo(p.clone())).cloned()).collect();
                        if photos.is_empty() {
                            continue;
                        }
                        let names: Vec<String> = book.albums.iter().map(|a| a.name.clone()).collect();
                        let base = free_name(&w.name, &[]);
                        let all: BTreeSet<&String> = photos.iter().collect();
                        let same = |a: &&Album| (a.name == base || a.name.starts_with(&format!("{base} ("))) && a.photos.iter().collect::<BTreeSet<_>>() == all;
                        if let Some(a) = book.albums.iter().find(same) {
                            mine.insert(w.id.clone(), a.id.clone());
                            continue;
                        }
                        let id = free_id("a", &w.id, |i| book.albums.iter().any(|a| a.id == i));
                        book.albums.push(Album { id: id.clone(), name: free_name(&w.name, &names), photos });
                        mine.insert(w.id.clone(), id.clone());
                        made.push(id);
                    }
                })
                .map_err(broken)?;
        }
        goal.made_albums.extend(made.iter().cloned());
        let Some(entry) = goal.entry.clone() else {
            job.take.added = goal.made_albums.clone();
            self.photos_changed();
            return Ok(());
        };
        job.take.fresh += made.len() as u32;
        self.photos_changed();
        let mut shows: Vec<Show> = Vec::new();
        let mut lost = 0;
        for p in &entry.parts {
            let base = match p.kind.as_str() {
                _ if p.lacks.is_some() => continue,
                "page" => goal.got.get(&Step::Page(p.id.clone())).map(|id| Show::Design { id: id.clone() }),
                "photo" => goal.got.get(&Step::Photo(p.id.clone())).map(|name| Show::Photo { name: name.clone() }),
                "all" => Some(Show::Album { id: ALBUM_ALL.into() }),
                _ => mine.get(&p.id).map(|id| Show::Album { id: id.clone() }),
            };
            match (base, p.memory) {
                (Some(Show::Album { id }), Some(line)) => {
                    let head = if line { "erinnerungen" } else { "erinnerungen-ohne" };
                    shows.push(Show::Album { id: if id == ALBUM_ALL { head.into() } else { format!("{head}:{id}") } });
                }
                (Some(s), _) => shows.push(s),
                (None, _) => lost += 1,
            }
        }
        log::debug!("Eintrag übernehmen: {} Teile, {lost} fehlen", shows.len());
        // Ohne Inhalt gibt es keinen Eintrag, der Plan bleibt, wie er ist.
        if shows.is_empty() {
            job.take.failed = job.take.failed.max(1);
            return Ok(());
        }
        // War jemand am Plan schneller, gilt dessen Stand.
        for _ in 0..5 {
            let (mut plan, rev) = self.store().plan();
            let mut list = None;
            let show = match entry.every_minutes {
                None => shows[0].clone(),
                Some(every_minutes) => {
                    let id = plan.playlists.iter().find(|p| p.every_minutes == every_minutes && p.order == entry.order && p.items == shows).map(|p| p.id.clone());
                    Show::Playlist {
                        id: id.unwrap_or_else(|| {
                            let id = free_id("p", &goal.wish, |i| plan.playlists.iter().any(|p| p.id == i));
                            let names: Vec<String> = plan.playlists.iter().map(|p| p.name.clone()).collect();
                            plan.playlists.push(Playlist { id: id.clone(), name: free_name(&title(&entry), &names), every_minutes, order: entry.order, items: shows.clone() });
                            list = Some(id.clone());
                            id
                        }),
                    }
                }
            };
            // Genau dieser Eintrag steht schon im Plan.
            if plan.entries.iter().any(|e| e.enabled && e.show == show && e.when == entry.when) {
                (job.take.here, job.take.failed) = (job.take.total, 0);
                return Ok(());
            }
            let id = free_id("e", &goal.wish, |i| plan.entries.iter().any(|e| e.id == i));
            pages::insert(&mut plan.entries, Entry { id: id.clone(), name: title(&entry), enabled: true, show, when: entry.when.clone() });
            if plan.entries.len() > MOST.0 || plan.playlists.len() > MOST.1 {
                return Err(PeerError::NoSpace);
            }
            match self.store().set_plan(plan, &rev) {
                Ok(_) => {
                    (goal.made_entry, goal.made_list) = (Some(id.clone()), list);
                    job.take.added = vec![id];
                    self.plan_changed();
                    return Ok(());
                }
                Err(StoreError::Conflict) => {}
                Err(e) => return Err(broken(e)),
            }
        }
        Err(PeerError::Io)
    }

    /// Nimmt erst den Eintrag heraus, dann nur das, was dafür neu entstand und
    /// inzwischen nichts anderes benutzt.
    pub(crate) fn goal_back(&self, mut job: MutexGuard<'_, Job>) -> Result<Take, PeerError> {
        let job_ = &mut *job;
        let Some(goal) = &mut job_.goal else { return Err(PeerError::NotFound) };
        let mut tries = 0;
        while goal.made_entry.is_some() || goal.made_list.is_some() {
            let (mut plan, rev) = self.store().plan();
            plan.entries.retain(|e| Some(&e.id) != goal.made_entry.as_ref());
            let used = |id: &String| {
                let show = Show::Playlist { id: id.clone() };
                plan.default.as_ref() == Some(&show) || plan.entries.iter().any(|e| e.show == show)
            };
            let drop = goal.made_list.clone().filter(|id| !used(id));
            plan.playlists.retain(|p| Some(&p.id) != drop.as_ref());
            match self.store().set_plan(plan, &rev) {
                Ok(_) => (goal.made_entry, goal.made_list) = (None, None),
                Err(StoreError::Conflict) if tries < 5 => tries += 1,
                Err(e) => return Err(broken(e)),
            }
        }
        let shown = self.shown_page().is_some_and(|n| job_.pages.iter().any(|p| p.id == n))
            || self.shown_photo().is_some_and(|n| goal.photos.contains(&n))
            || self.shown_album().is_some_and(|n| goal.made_albums.iter().any(|a| n.ends_with(a.as_str())));
        if shown {
            self.show(None);
        }
        let now = self.now();
        let plan = serde_json::to_string(&self.store().plan().0).unwrap_or_default();
        let mut failed = false;
        for p in job_.pages.iter().rev().filter(|p| !plan.contains(&format!("\"{}\"", p.id))) {
            failed |= pages::undo(self.store(), p, now).map_err(broken).is_err();
        }
        let rest = Taken::of(goal.photos.clone(), goal.made_albums.clone());
        // Zweimal: Was eine Seite mitbrachte, kann bis eben noch ein Album benutzt haben.
        for p in std::iter::once(&rest).chain(job_.pages.iter().filter(|p| !plan.contains(&format!("\"{}\"", p.id)))) {
            failed |= pages::undo(self.store(), p, now).map_err(broken).is_err();
        }
        if failed {
            return Err(PeerError::Io);
        }
        *goal = Goal { ready: true, ..Goal::default() };
        let gone: Vec<String> = std::mem::take(&mut job_.pages).into_iter().map(|p| p.id).collect();
        (job_.take.state, job_.take.error, job_.take.fresh) = (TakeState::Undone, None, 0);
        job_.take.added.clear();
        job_.take.gaps.clear();
        job_.take.open.clear();
        job_.left.clear();
        let t = job_.take.clone();
        std::mem::drop(job);
        self.photos_changed();
        gone.iter().for_each(|p| self.pages_changed(p));
        self.plan_changed();
        Ok(t)
    }
}

/// Name des Eintrags; ohne eigenen der des Inhalts.
fn title(e: &ShelfEntry) -> String {
    let named = std::iter::once(&e.name).chain(e.parts.iter().map(|p| &p.title)).find(|n| !n.trim().is_empty()).cloned();
    named.unwrap_or_else(|| say!(de: "Übernommen", en: "Copied").get(eink_core::text::spoken()).to_string())
}
