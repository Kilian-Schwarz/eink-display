//! Fotos vom anderen Rahmen übernehmen: ein Auftrag zugleich, ein eigener Faden,
//! ein Foto nach dem anderen. Der Stand steht nur im Speicher.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eink_core::{
    Override, OverrideShow, PeerError, Shelf, Show, StoreError, Take, TakeState, MAX_TAKE, SHELF_IMAGES, SHELF_PAGE,
};

use eink_sync::{valid_shelf_id, ALBUM, ALBUMS, PAGES, PHOTOS, PLAN};
use eink_web::pages::{self, Taken};

use crate::peers::Sync;
use crate::take_plan::Goal;

#[cfg(test)]
#[path = "take_tests.rs"]
pub(crate) mod tests;

/// Pausen, bevor ein Abriss gemeldet wird: Funklöcher dauern oft nur Sekunden.
#[cfg(not(test))]
const RETRY: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(4), Duration::from_secs(10)];
#[cfg(test)]
const RETRY: [Duration; 3] = [Duration::from_millis(10); 3];

#[derive(Default)]
pub(crate) struct Takes {
    pub(crate) job: Mutex<Job>,
    pub(crate) stop: AtomicBool,
}

#[derive(Default)]
pub(crate) struct Job {
    pub(crate) take: Take,
    /// Nur bei Seiten: was je Seite neu entstand.
    pub(crate) pages: Vec<Taken>,
    pub(crate) left: VecDeque<Step>,
    /// Bei Alben und Plan: was am Ende daraus wird.
    pub(crate) goal: Option<Goal>,
}

/// Ein Stück der Arbeit: ein Foto oder eine Seite.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    Photo(String),
    Page(String),
}

enum One {
    New(String),
    Page(Box<Taken>),
    /// Unter diesem Namen schon hier.
    Here(String),
    /// Der Auftrag weiß jetzt, was er alles braucht.
    Ready,
    Failed,
    Stopped,
}

impl Takes {
    pub(crate) fn lock(&self) -> MutexGuard<'_, Job> {
        self.job.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn state(&self) -> Take {
        self.lock().take.clone()
    }

    pub(crate) fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Wartet kurz auf das Ende des laufenden Stücks; dauert es länger, steht in
    /// der Antwort noch `running`.
    pub(crate) fn stop(&self) -> Take {
        self.stop.store(true, Ordering::SeqCst);
        for _ in 0..30 {
            let t = self.state();
            if t.state != TakeState::Running {
                return t;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        self.state()
    }

    /// Schläft, bis die Zeit um ist oder jemand abbricht.
    fn rest(&self, d: Duration) {
        let end = std::time::Instant::now() + d;
        while !self.stopping() && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn known(what: &str) -> Result<(), PeerError> {
    if [PHOTOS, PAGES, ALBUMS, PLAN].contains(&what) { Ok(()) } else { Err(PeerError::Invalid) }
}

impl Sync {
    /// Name des Partners, wenn er überhaupt gefragt werden kann.
    fn partner_name(&self, id: &str) -> Result<String, PeerError> {
        let name = self.node().peer_name(id).ok_or(PeerError::NotFound)?;
        if self.own().offline() { Err(PeerError::Unreachable) } else { Ok(name) }
    }

    pub(crate) fn look(&self, id: &str, what: &str, page: u32) -> Result<Shelf, PeerError> {
        if !what.strip_prefix(ALBUM).is_some_and(|a| valid_shelf_id(ALBUMS, a)) {
            known(what)?;
        }
        let name = self.partner_name(id)?;
        if what == PLAN {
            let entries = self.foreign_plan(id, &mut self.link())?;
            let total = entries.len() as u32;
            return Ok(Shelf { id: id.into(), name, list: Vec::new(), entries, total, page: 0, pages: 1, room: self.node().room() });
        }
        let (mut list, total) = self.node().look(&id.to_string(), what, page, &mut self.link())?;
        let copies = if what == PAGES { pages::copies(self.store()) } else { BTreeMap::new() };
        for p in &mut list {
            p.here = match what {
                PAGES => copies.contains_key(&pages::mark(id, &p.id, p.added)),
                ALBUMS => false,
                _ => self.store().photo_here(&p.id, p.size),
            };
        }
        let pages = total.div_ceil(SHELF_PAGE as u32);
        Ok(Shelf { id: id.into(), name, list, entries: Vec::new(), total, page, pages, room: self.node().room() })
    }

    pub(crate) fn peek(&self, id: &str, what: &str, ids: &[String]) -> Result<Vec<(String, Vec<u8>)>, PeerError> {
        if ![PHOTOS, PAGES].contains(&what) || ids.len() > SHELF_IMAGES || !ids.iter().all(|i| valid_shelf_id(what, i)) {
            return Err(PeerError::Invalid);
        }
        self.partner_name(id)?;
        self.node().peek(&id.to_string(), what, ids, &mut self.link())
    }

    pub(crate) fn take_start(&self, id: &str, what: &str, ids: &[String], show: bool) -> Result<Take, PeerError> {
        known(what)?;
        let mut seen = HashSet::new();
        let ids: Vec<&String> = ids.iter().filter(|i| seen.insert(*i)).collect();
        // Ein Album oder ein Eintrag je Auftrag; was dazu gehört, sucht der Auftrag selbst zusammen.
        let whole = [ALBUMS, PLAN].contains(&what);
        let valid = |i: &&String| if what == PLAN { valid_mark(i) } else { valid_shelf_id(what, i) };
        if ids.is_empty() || ids.len() > if whole { 1 } else { MAX_TAKE } || !ids.iter().all(valid) || show && (whole || ids.len() != 1) {
            return Err(PeerError::Invalid);
        }
        let goal = whole.then(|| Goal::new(ids[0]));
        let total = ids.len() as u32;
        let left = match what {
            PHOTOS => ids.into_iter().cloned().map(Step::Photo).collect(),
            PAGES => ids.into_iter().cloned().map(Step::Page).collect(),
            _ => VecDeque::new(),
        };
        let name = self.partner_name(id)?;
        if self.node().room() == 0 {
            return Err(PeerError::NoSpace);
        }
        let mut job = self.takes.lock();
        if job.take.state == TakeState::Running {
            return Err(PeerError::Busy);
        }
        let take = Take { what: what.into(), nr: job.take.nr + 1, id: id.into(), name, total, shown: show, ..Take::default() };
        *job = Job { take, left, pages: Vec::new(), goal };
        self.launch(job)
    }

    pub(crate) fn take_again(&self) -> Result<Take, PeerError> {
        let mut job = self.takes.lock();
        match job.take.state {
            TakeState::Running => return Err(PeerError::Busy),
            TakeState::Stopped | TakeState::Broken => {}
            _ => return Err(PeerError::NotFound),
        }
        job.take.name = self.partner_name(&job.take.id)?;
        job.take.nr += 1;
        self.launch(job)
    }

    fn launch(&self, mut job: MutexGuard<'_, Job>) -> Result<Take, PeerError> {
        let me = self.me().ok_or(PeerError::Io)?;
        (job.take.state, job.take.error) = (TakeState::Running, None);
        self.takes.stop.store(false, Ordering::SeqCst);
        if let Err(e) = std::thread::Builder::new().name("take".into()).spawn(move || me.work_off()) {
            log::error!("Fotos übernehmen: {e}");
            (job.take.state, job.take.error) = (TakeState::Broken, Some(PeerError::Io));
            return Err(PeerError::Io);
        }
        Ok(job.take.clone())
    }

    /// Legt nur das neu Angelegte in den Papierkorb.
    pub(crate) fn take_back(&self) -> Result<Take, PeerError> {
        let mut job = self.takes.lock();
        if job.take.state == TakeState::Running {
            return Err(PeerError::Busy);
        }
        if job.take.added.is_empty() && job.take.fresh == 0 {
            return Err(PeerError::NotFound);
        }
        if job.goal.is_some() {
            return self.goal_back(job);
        }
        if self.shown_photo().is_some_and(|n| job.take.added.contains(&n)) {
            self.show(None);
        }
        if job.take.what == PAGES {
            return self.pages_back(job);
        }
        let mut kept = Vec::new();
        for name in std::mem::take(&mut job.take.added) {
            match self.store().trash_image(&name, self.now()) {
                Ok(()) | Err(StoreError::NotFound) => {}
                Err(e) => {
                    log::error!("Rückgängig: {e}");
                    kept.push(name);
                }
            }
        }
        job.take.added = kept;
        let all = job.take.added.is_empty();
        if all {
            (job.take.state, job.take.error, job.take.shown) = (TakeState::Undone, None, false);
            job.left.clear();
        }
        let t = job.take.clone();
        drop(job);
        self.photos_changed();
        if all { Ok(t) } else { Err(PeerError::Io) }
    }

    fn pages_back(&self, mut job: MutexGuard<'_, Job>) -> Result<Take, PeerError> {
        if self.shown_page().is_some_and(|n| job.take.added.contains(&n)) {
            self.show(None);
        }
        let all = std::mem::take(&mut job.pages);
        // Zuletzt Angelegtes zuerst: Eine spätere Seite kann Fotos einer früheren mitbenutzen.
        for p in all.iter().rev() {
            if let Err(e) = pages::undo(self.store(), p, self.now()) {
                log::error!("Rückgängig: {e}");
                job.pages.insert(0, p.clone());
            }
        }
        // Was beim ersten Mal noch gebraucht wurde, ist jetzt vielleicht frei.
        if job.pages.is_empty() {
            for p in &all {
                let _ = pages::undo(self.store(), p, self.now());
            }
        }
        job.take.added = job.pages.iter().map(|p| p.id.clone()).collect();
        let done = job.pages.is_empty();
        if done {
            (job.take.state, job.take.error, job.take.shown) = (TakeState::Undone, None, false);
            job.take.gaps.clear();
            job.left.clear();
        }
        let t = job.take.clone();
        drop(job);
        for p in &all {
            self.pages_changed(&p.id);
        }
        if done { Ok(t) } else { Err(PeerError::Io) }
    }

    fn work_off(self: Arc<Self>) {
        // Auch nach einem Absturz des Fadens muss ein neuer Auftrag gehen.
        struct Guard<'a>(&'a Takes);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                let mut job = self.0.lock();
                if job.take.state == TakeState::Running {
                    (job.take.state, job.take.error) = (TakeState::Broken, Some(PeerError::Io));
                }
            }
        }
        let guard = Guard(&self.takes);
        let mut sizes = self.store().photo_sizes();
        let mut tries = RETRY.iter();
        let mut new = false;
        let (state, error) = loop {
            let (peer, step, wish) = {
                let job = self.takes.lock();
                let wish = job.goal.as_ref().filter(|g| !g.ready).map(|g| g.wish.clone());
                match job.left.front() {
                    None if wish.is_none() && job.goal.is_some() => {
                        drop(job);
                        break match self.finish() {
                            Ok(()) => (TakeState::Done, None),
                            Err(e) => (TakeState::Broken, Some(e)),
                        };
                    }
                    None if wish.is_none() => break (TakeState::Done, None),
                    step => (job.take.id.clone(), step.cloned(), wish),
                }
            };
            let paged = matches!(step, Some(Step::Page(_)));
            let one = if self.takes.stopping() {
                Ok(One::Stopped)
            } else if self.own().offline() {
                Err(PeerError::Unreachable)
            } else if let Some(wish) = &wish {
                self.prepare(&peer, wish).map(|()| One::Ready)
            } else {
                match &step {
                    Some(Step::Page(page)) => self.take_page(&peer, page),
                    Some(Step::Photo(photo)) => self.take_one(&peer, photo, &mut sizes),
                    None => Ok(One::Ready),
                }
            };
            let one = match one {
                Err(PeerError::Unreachable | PeerError::Busy) if tries.len() > 0 => {
                    self.takes.rest(*tries.next().unwrap_or(&RETRY[0]));
                    continue;
                }
                // Album oder Eintrag gibt es dort so nicht mehr.
                Err(PeerError::NotFound) if wish.is_some() => {
                    let mut job = self.takes.lock();
                    (job.take.done, job.take.failed) = (1, 1);
                    break (TakeState::Done, None);
                }
                Err(PeerError::NotFound) => One::Failed,
                Err(e) => break (TakeState::Broken, Some(e)),
                Ok(One::Stopped) => break (TakeState::Stopped, None),
                Ok(one) => one,
            };
            tries = RETRY.iter();
            if matches!(one, One::Ready) {
                continue;
            }
            let mut job = self.takes.lock();
            let job = &mut *job;
            job.left.pop_front();
            job.take.done += 1;
            let have = match one {
                One::New(name) => {
                    new = true;
                    match &mut job.goal {
                        Some(g) => {
                            g.photos.push(name.clone());
                            job.take.fresh += 1;
                        }
                        None => job.take.added.push(name.clone()),
                    }
                    Some(name)
                }
                One::Page(taken) => {
                    self.pages_changed(&taken.id);
                    match job.goal {
                        Some(_) => job.take.fresh += 1,
                        None => job.take.added.push(taken.id.clone()),
                    }
                    if job.take.open.is_empty() && !taken.gaps.is_empty() {
                        job.take.open = taken.id.clone();
                    }
                    for g in &taken.gaps {
                        if !job.take.gaps.contains(g) {
                            job.take.gaps.push(g.clone());
                        }
                    }
                    let id = taken.id.clone();
                    job.pages.push(*taken);
                    Some(id)
                }
                One::Here(name) => {
                    job.take.here += 1;
                    Some(name)
                }
                _ => {
                    job.take.failed += 1;
                    None
                }
            };
            if let (Some(g), Some(step), Some(name)) = (&mut job.goal, step, &have) {
                g.got.insert(step, name.clone());
            }
            if job.take.shown {
                match have {
                    Some(name) => {
                        // Erst muss die Engine das Foto kennen.
                        self.photos_changed();
                        let show = if paged { Show::Design { id: name } } else { Show::Photo { name } };
                        self.show(Some(Override { show: OverrideShow::Show(show), until: None }));
                    }
                    None => job.take.shown = false,
                }
            }
        };
        if new {
            self.photos_changed();
        }
        {
            let mut job = self.takes.lock();
            (job.take.state, job.take.error) = (state, error);
        }
        drop(guard);
    }

    fn take_page(&self, peer: &str, page: &str) -> Result<One, PeerError> {
        let peer = peer.to_string();
        let mut link = self.link();
        // Der Stand der Liste sagt, ob genau diese Fassung schon hier liegt.
        let mut from = 0;
        let added = loop {
            let (list, total) = self.node().look(&peer, PAGES, from, &mut link)?;
            if let Some(p) = list.iter().find(|p| p.id == page) {
                break p.added;
            }
            from += 1;
            if list.is_empty() || from >= total.div_ceil(SHELF_PAGE as u32).min(20) {
                return Ok(One::Failed);
            }
        };
        let mark = pages::mark(&peer, page, added);
        if let Some(id) = pages::copies(self.store()).remove(&mark) {
            return Ok(One::Here(id));
        }
        let o = match self.node().open_photo(&peer, PAGES, page, &mut link) {
            Err(PeerError::Io) => return Ok(One::Failed),
            o => o?,
        };
        let go = || !self.takes.stopping();
        let path = match self.node().fetch_photo(&peer, PAGES, page, &o, &mut link, &go) {
            Ok(Some(p)) => p,
            Ok(None) => return Ok(One::Stopped),
            Err(PeerError::Io) => return Ok(One::Failed),
            Err(e) => return Err(e),
        };
        let r = pages::take(self.store(), &path, page.starts_with(eink_core::OWN_TEMPLATE), &mark, self.now());
        self.node().drop_part(&o.sha256);
        match r {
            Ok(taken) => Ok(One::Page(Box::new(taken))),
            Err(e @ (StoreError::Full | StoreError::Io(_))) => Err(broken(e)),
            Err(_) => Ok(One::Failed),
        }
    }

    fn take_one(&self, peer: &str, photo: &str, sizes: &mut BTreeMap<u64, Vec<PathBuf>>) -> Result<One, PeerError> {
        let store = self.store();
        // Trägt der Name die Prüfsumme, braucht es den anderen dafür nicht.
        if store.photo_here(photo, u64::MAX) {
            return Ok(One::Here(photo.into()));
        }
        let peer = peer.to_string();
        let mut link = self.link();
        let o = match self.node().open_photo(&peer, PHOTOS, photo, &mut link) {
            // Größe oder Prüfsumme ergeben keinen Sinn. Der Rest geht trotzdem.
            Err(PeerError::Io) => return Ok(One::Failed),
            o => o?,
        };
        let same = |p: &&PathBuf| self.node().sum(p).is_some_and(|s| s == o.sha256);
        if let Some(p) = sizes.get(&o.size).and_then(|l| l.iter().find(same)) {
            return Ok(One::Here(p.file_name().unwrap_or_default().to_string_lossy().into_owned()));
        }
        if store.restore_same(photo).map_err(broken)? {
            return Ok(One::New(photo.into()));
        }
        let name = store.name_for(photo, &o.sha256);
        if store.photo_here(&name, u64::MAX) {
            return Ok(One::Here(name));
        }
        let go = || !self.takes.stopping();
        let path = match self.node().fetch_photo(&peer, PHOTOS, photo, &o, &mut link, &go) {
            Ok(Some(p)) => p,
            Ok(None) => return Ok(One::Stopped),
            // Die Prüfsumme stimmt auch beim zweiten Mal nicht.
            Err(PeerError::Io) => return Ok(One::Failed),
            Err(e) => return Err(e),
        };
        let r = store.take_photo(&name, &path, &o.extra, self.now());
        self.node().drop_part(&o.sha256);
        match r {
            Ok(true) => {
                let path = store.dir().join("uploaded_images").join(&name);
                sizes.entry(o.size).or_default().push(path);
                Ok(One::New(name))
            }
            Ok(false) => Ok(One::Here(name)),
            Err(e @ (StoreError::Full | StoreError::Io(_))) => Err(broken(e)),
            Err(e) => {
                log::warn!("Ein Foto vom anderen Rahmen ließ sich nicht übernehmen: {e}");
                Ok(One::Failed)
            }
        }
    }
}

/// Kennzeichen eines fremden Eintrags, siehe [`Sync::foreign_plan`].
fn valid_mark(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn broken(e: StoreError) -> PeerError {
    log::error!("Fotos übernehmen: {e}");
    if matches!(e, StoreError::Full) { PeerError::NoSpace } else { PeerError::Io }
}
