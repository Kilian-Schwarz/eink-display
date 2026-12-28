//! Attrappen für Tests, hinter `feature = "testing"`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};

use crate::clock::{plausible, Clock, ClockRefused};
use crate::decode::{decode_image, Decoded};
use crate::engine::*;
use crate::frame::{Frame, PanelMode};
use crate::net::{NetMode, NetStatus};
use crate::photos::PhotoExtra;
use crate::ports::PortError;
use crate::plan::{Catalog, Override, PhotoKey, Reason, Resolved, Target};
use crate::reply::Reply;
use crate::source::{Fetched, SourceData, SourceKey, SourceView};
use crate::ticks::{ClockTicks, SecondsWish};
use crate::view::{BoxState, ElementBox, MediaView};
use crate::wear::{WearForecast, WearLevel};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Uhr, die nur läuft, wenn der Test sie stellt.
pub struct FakeClock(Mutex<(Timestamp, Duration, bool)>, Mutex<bool>);

impl FakeClock {
    pub fn new(now: Timestamp) -> Self {
        FakeClock(Mutex::new((now, Duration::ZERO, true)), Mutex::new(false))
    }

    /// Zeitpunkt wie `2027-03-28T09:00[Europe/Berlin]` oder `…Z`.
    pub fn at(text: &str) -> Self {
        let now = text
            .parse::<Timestamp>()
            .or_else(|_| text.parse::<jiff::Zoned>().map(|z| z.timestamp()))
            .expect("Zeitpunkt im Test");
        Self::new(now)
    }

    /// Lässt Zeit vergehen.
    pub fn advance(&self, by: Duration) {
        let mut s = lock(&self.0);
        s.0 += SignedDuration::try_from(by).expect("Dauer im Test");
        s.1 += by;
    }

    /// Stellt die Uhr wie NTP: `mono` läuft davon unberührt weiter.
    pub fn jump_to(&self, now: Timestamp) {
        lock(&self.0).0 = now;
    }

    pub fn set_synced(&self, synced: bool) {
        lock(&self.0).2 = synced;
        *lock(&self.1) = false;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Timestamp {
        lock(&self.0).0
    }

    fn mono(&self) -> Duration {
        lock(&self.0).1
    }

    fn synced(&self) -> bool {
        lock(&self.0).2
    }

    fn set_from_phone(&self, now: Timestamp) -> Result<(), ClockRefused> {
        if self.synced() && !self.from_phone() {
            return Err(ClockRefused::Synced);
        }
        if !plausible(now) {
            return Err(ClockRefused::Implausible);
        }
        let mut s = lock(&self.0);
        (s.0, s.2) = (now, true);
        *lock(&self.1) = true;
        Ok(())
    }

    fn from_phone(&self) -> bool {
        *lock(&self.1)
    }
}

/// Quellen aus dem Speicher.
#[derive(Clone, Debug, Default)]
pub struct MapSources(pub HashMap<SourceKey, Arc<Fetched>>);

impl MapSources {
    /// Erfolgreich abgerufene Daten.
    pub fn with(mut self, key: SourceKey, data: SourceData, fetched_at: Timestamp) -> Self {
        let fetched = Fetched {
            data,
            fetched_at,
            failing_since: None,
            error: None,
        };
        self.0.insert(key, Arc::new(fetched));
        self
    }
}

impl SourceView for MapSources {
    fn get(&self, key: &SourceKey) -> Option<Arc<Fetched>> {
        self.0.get(key).cloned()
    }
}

/// Inhalte für die Planung aus dem Speicher.
#[derive(Clone, Debug, Default)]
pub struct MapCatalog {
    pub designs: HashSet<String>,
    pub albums: BTreeMap<String, Vec<PhotoKey>>,
}

impl Catalog for MapCatalog {
    fn design_exists(&self, id: &str) -> bool {
        self.designs.contains(id)
    }

    fn album(&self, id: &str) -> Vec<PhotoKey> {
        let mut keys = self.albums.get(id).cloned().unwrap_or_default();
        keys.sort_by(|a, b| a.name.cmp(&b.name));
        keys
    }
}

/// Bilder und Schriften aus einem flachen Ordner. Dekodiert bei jedem Aufruf.
#[derive(Clone, Debug, Default)]
pub struct DirMedia {
    pub dir: PathBuf,
    pub photos: BTreeMap<String, PhotoExtra>,
    pub albums: BTreeMap<String, Vec<PhotoKey>>,
}

impl DirMedia {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        DirMedia {
            dir: dir.into(),
            ..Default::default()
        }
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        if name.contains(['/', '\\']) || name.starts_with('.') {
            return None;
        }
        std::fs::read(self.dir.join(name)).ok()
    }
}

impl MediaView for DirMedia {
    fn image(&self, name: &str) -> Option<Arc<Decoded>> {
        decode_image(&self.read(name)?).ok().map(Arc::new)
    }

    fn photo(&self, name: &str) -> PhotoExtra {
        self.photos.get(name).cloned().unwrap_or_default()
    }

    fn font(&self, name: &str) -> Option<Arc<Vec<u8>>> {
        self.read(name).map(Arc::new)
    }

    fn album(&self, id: &str) -> Vec<PhotoKey> {
        self.albums.get(id).cloned().unwrap_or_default()
    }
}

/// Engine, die Aufrufe mitschreibt und sofort ein Muster liefert.
pub struct FakeEngine {
    state: Mutex<FakeState>,
}

struct FakeState {
    status: Status,
    shown: Option<Arc<Frame>>,
    private: bool,
    ack: ShowAck,
    drop_renders: bool,
    renders: Vec<RenderRequest>,
    overrides: Vec<Option<Override>>,
    changes: Vec<Change>,
    thumbs: BTreeMap<String, (String, PathBuf)>,
    wanted: Vec<String>,
    getauscht: Vec<bool>,
}

impl Default for FakeEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeEngine {
    pub fn set_thumb(&self, page: &str, v: &str, file: PathBuf) {
        lock(&self.state).thumbs.insert(page.into(), (v.into(), file));
    }

    /// Seiten, die über `GET /api/thumbs` gewünscht wurden.
    pub fn wanted(&self) -> Vec<String> {
        lock(&self.state).wanted.clone()
    }

    pub fn new() -> Self {
        let now = "2027-03-01T08:00:00Z".parse().expect("fester Zeitpunkt");
        let frame = Frame::filled(800, 480, PanelMode::Mono, 1);
        let status = Status {
            following: None,
            shown: Some(ShownPage {
                hash: frame.hash(),
                page: Target::Builtin,
                reason: Reason::Fallback,
                since: now,
            }),
            next: None,
            override_: None,
            panel: PanelStatus {
                mode: PanelMode::Mono,
                state: PanelState::Idle,
                last_full: Some(now),
                last_partial: None,
                error: None,
                next_full_allowed_s: 0,
            },
            clock: ClockStatus {
                synced: true,
                time: now,
                timezone: "Europe/Berlin".into(),
                ticks: ClockTicks { tick_s: 300, possible: true, ..ClockTicks::default() },
            },
            sources: Vec::new(),
            wear: WearStatus {
                full: 1,
                partial: 0,
                at_least: false,
                forecast: WearForecast {
                    used_percent: None,
                    age_percent: None,
                    per_day_full: 1.0,
                    per_day_partial: 0.0,
                    years_left: None,
                    limited_by: None,
                    level: WearLevel::Ok,
                },
            },
            net: NetStatus {
                mode: NetMode::Unmanaged,
                ssid: None,
                ip: None,
                signal: None,
                name: "eink".into(),
            },
            storage: StorageStatus { free_mb: 1000 },
            version: env!("CARGO_PKG_VERSION").into(),
            uptime_s: 60,
            rss_kb: 20_000,
        };
        FakeEngine {
            state: Mutex::new(FakeState {
                status,
                shown: Some(Arc::new(frame)),
                private: false,
                ack: ShowAck {
                    accepted: true,
                    starts_in_s: 0,
                    takes_s: 5,
                },
                drop_renders: false,
                renders: Vec::new(),
                overrides: Vec::new(),
                changes: Vec::new(),
                thumbs: BTreeMap::new(),
                wanted: Vec::new(),
                getauscht: Vec::new(),
            }),
        }
    }

    pub fn set_status(&self, change: impl FnOnce(&mut Status)) {
        change(&mut lock(&self.state).status);
    }

    pub fn set_shown(&self, frame: Option<Frame>) {
        lock(&self.state).shown = frame.map(Arc::new);
    }

    /// Aufrufe von `display_getauscht`.
    pub fn getauscht(&self) -> Vec<bool> {
        lock(&self.state).getauscht.clone()
    }

    pub fn set_ack(&self, ack: ShowAck) {
        lock(&self.state).ack = ack;
    }

    /// Verwirft Renderaufträge, als hätte eine neuere Anfrage sie überholt.
    pub fn drop_renders(&self, on: bool) {
        lock(&self.state).drop_renders = on;
    }

    pub fn renders(&self) -> Vec<RenderRequest> {
        lock(&self.state).renders.clone()
    }

    pub fn overrides(&self) -> Vec<Option<Override>> {
        lock(&self.state).overrides.clone()
    }

    pub fn changes(&self) -> Vec<Change> {
        lock(&self.state).changes.clone()
    }
}

impl FakeEngine {
    pub fn set_private(&self, private: bool) {
        lock(&self.state).private = private;
    }
}

impl Engine for FakeEngine {
    fn render(&self, req: RenderRequest, reply: Reply<RenderReply>) {
        let mut s = lock(&self.state);
        s.renders.push(req.clone());
        if s.drop_renders {
            return;
        }
        let mode = req.mode.unwrap_or(s.status.panel.mode);
        drop(s);

        let mut frame = Frame::filled(800, 480, mode, 1);
        for (i, p) in frame.pixels.iter_mut().enumerate() {
            *p = ((i / 800 / 40 + i % 800 / 40) % usize::from(mode.levels())) as u8;
        }
        let boxes = match &req.page {
            PageRef::Inline(design) => design
                .elements
                .iter()
                .map(|e| ElementBox {
                    id: e.id.clone(),
                    x: e.x as i32,
                    y: e.y as i32,
                    w: e.width as i32,
                    h: e.height as i32,
                    font_size: None,
                    state: BoxState::Ok,
                    fitted: None,
                    ends: None,
                })
                .collect(),
            _ => Vec::new(),
        };
        let resolved = matches!(req.page, PageRef::PlanAt).then_some(Resolved {
            line: Default::default(),
            target: Target::Builtin,
            reason: Reason::Fallback,
        });
        reply.send(RenderReply {
            frame,
            boxes,
            resolved,
            loading: false,
        });
    }

    fn display_getauscht(&self, zurueck: bool) -> Result<(), PortError> {
        lock(&self.state).getauscht.push(zurueck);
        Ok(())
    }

    /// Wie die Engine, nur ohne Uhr: Der Wunsch steht gleich im Status.
    fn seconds(&self, wish: Option<SecondsWish>) -> Result<ClockTicks, PortError> {
        let mut s = lock(&self.state);
        let ticks = &mut s.status.clock.ticks;
        if !ticks.possible && wish.is_some() {
            let why = ticks.why.clone().unwrap_or_default();
            return Err(PortError::new(409, "no_seconds", why));
        }
        ticks.seconds = wish.is_some();
        ticks.tick_s = wish.map_or(300, |w| w.step);
        Ok(ticks.clone())
    }

    fn show_now(&self, ov: Option<Override>) -> ShowAck {
        let mut s = lock(&self.state);
        s.status.override_.clone_from(&ov);
        s.overrides.push(ov);
        s.ack
    }

    fn changed(&self, what: Change) {
        lock(&self.state).changes.push(what);
    }

    fn status(&self) -> Status {
        lock(&self.state).status.clone()
    }

    fn shown(&self) -> Option<Arc<Frame>> {
        lock(&self.state).shown.clone()
    }

    fn shown_private(&self) -> bool {
        lock(&self.state).private
    }

    fn thumbs(&self, want: &[String]) -> BTreeMap<String, Thumb> {
        let mut s = lock(&self.state);
        s.wanted.extend_from_slice(want);
        let fresh = |(k, (v, _)): (&String, &(String, _))| (k.clone(), Thumb { v: v.clone(), fresh: true });
        s.thumbs.iter().map(fresh).collect()
    }

    fn thumb(&self, page: &str) -> Option<(String, PathBuf)> {
        lock(&self.state).thumbs.get(page).cloned()
    }
}
