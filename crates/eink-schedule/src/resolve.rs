//! Auflösung nach Vertrag 4.1: Jetzt anzeigen, Anlass, Wochenplan, Standard,
//! eingebautes Bild.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use eink_core::{
    Say,
    fresh_first, memories, Catalog, Memories, Order, Override, OverrideShow, PhotoKey, Plan, Playlist, Reason, Resolved, Show,
    Target, ALBUM_ALL,
};
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};

use crate::rotate::{permutation, rotation_index};
use crate::time::{wall_minutes, Window};

/// Wechsel eines Albums ohne Playlist.
const ALBUM_MINUTES: i64 = 180;

pub(crate) fn period(p: &Playlist) -> i64 {
    match p.every_minutes {
        0..=4 => ALBUM_MINUTES,
        n => i64::from(n),
    }
}

/// Durchgang und Zeitpunkt des Hinzufügens je Foto, für Album und Platz in der Playlist.
type Added = HashMap<(String, i64, usize), Rc<Vec<(i64, i64)>>>;
/// Playlist, Zahl ihrer verfügbaren Einträge und Stelle dieses Eintrags darin.
type Slot<'a> = (&'a Playlist, usize, usize);
/// Was ein Eintrag zeigt, und der Zusatz im Foto.
type Shown = (Target, Say);
type Albums = HashMap<(String, bool), Rc<Vec<PhotoKey>>>;
/// Gemischte Reihenfolge je Kennung, Durchgang und Länge.
type Shuffles = HashMap<(String, i64, usize), Rc<Vec<usize>>>;

/// Vorbereiteter Plan. Merkt sich die Alben, weil der Speicher bei jeder
/// Nachfrage den Bilderordner liest.
pub(crate) struct Resolver<'a> {
    pub plan: &'a Plan,
    active: Option<&'a str>,
    cat: &'a dyn Catalog,
    /// The plan has no default and the frame is new: photos instead of the empty page.
    idle: bool,
    /// Aktive Einträge in Vorrangfolge: erst Anlässe, dann Wochenplan.
    pub entries: Vec<(usize, Window)>,
    tz: TimeZone,
    albums: RefCell<Albums>,
    added: RefCell<Added>,
    shuffles: RefCell<Shuffles>,
}

impl<'a> Resolver<'a> {
    pub(crate) fn new(plan: &'a Plan, active: Option<&'a str>, cat: &'a dyn Catalog, tz: &TimeZone) -> Self {
        let mut entries: Vec<(usize, Window)> = plan
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.enabled)
            .filter_map(|(i, e)| Some((i, Window::parse(&e.when)?)))
            .collect();
        entries.sort_by_key(|(_, w)| w.dates.is_none());
        Resolver {
            plan,
            active,
            cat,
            idle: cat.idle_album(),
            entries,
            tz: tz.clone(),
            albums: RefCell::default(),
            added: RefCell::default(),
            shuffles: RefCell::default(),
        }
    }

    pub(crate) fn playlist(&self, id: &str) -> Option<&'a Playlist> {
        self.plan.playlists.iter().find(|p| p.id == id)
    }

    /// `wall` ist die Wanduhr zum Zeitpunkt `ts`.
    pub(crate) fn at(&self, ov: Option<&Override>, ts: Timestamp, wall: DateTime) -> Resolved {
        if let Some(Override {
            show: OverrideShow::Show(show),
            until,
        }) = ov
        {
            if until.is_none_or(|u| ts < u) {
                if let Some((target, line)) = self.chosen(show, ts, wall) {
                    return Resolved {
                        target,
                        line,
                        reason: Reason::Override,
                    };
                }
            }
        }
        for (i, window) in &self.entries {
            if !window.matches(wall) {
                continue;
            }
            let entry = &self.plan.entries[*i];
            if let Some((target, line)) = self.target(&entry.show, ts, wall) {
                let id = entry.id.clone();
                let reason = if window.dates.is_some() {
                    Reason::Occasion { entry: id }
                } else {
                    Reason::Weekly { entry: id }
                };
                return Resolved { target, line, reason };
            }
        }
        let default = self
            .plan
            .default
            .as_ref()
            .and_then(|s| self.target(s, ts, wall))
            .or_else(|| {
                let all = || self.target(&Show::Album { id: ALBUM_ALL.into() }, ts, wall);
                self.idle.then(all).flatten()
            })
            .or_else(|| {
                let id = self.active?;
                self.cat
                    .design_exists(id)
                    .then(|| (Target::Design(id.to_owned()), Say::default()))
            });
        match default {
            Some((target, line)) => Resolved {
                target,
                line,
                reason: Reason::Default,
            },
            None => Resolved {
                target: Target::Builtin,
                line: Say::default(),
                reason: Reason::Fallback,
            },
        }
    }

    /// Von Hand ausgesucht. „Ausgeblendet“ heißt nur, dass der Rahmen ein Foto
    /// nicht von selbst zeigt.
    fn chosen(&self, show: &Show, ts: Timestamp, wall: DateTime) -> Option<Shown> {
        match show {
            Show::Photo { name } if self.cat.photo_exists(name) => {
                Some((Target::Photo(name.clone()), Say::default()))
            }
            _ => self.target(show, ts, wall),
        }
    }

    /// `None`: nichts zu zeigen, der Eintrag wird übersprungen.
    fn target(&self, show: &Show, ts: Timestamp, wall: DateTime) -> Option<Shown> {
        match show {
            Show::Playlist { id } => {
                let list = self.playlist(id)?;
                let items: Vec<&Show> = list.items.iter().filter(|s| self.available(s)).collect();
                if items.is_empty() {
                    return None;
                }
                let n = items.len();
                let round = wall_minutes(wall).div_euclid(period(list));
                let at = self.index(&list.id, round, n, list.order);
                // Ein Album liefert bei jedem Durchgang sein nächstes Foto.
                self.single(items[at], ts, round.div_euclid(n as i64), Some((list, n, at)), list.order)
            }
            Show::Album { .. } => {
                let draw = wall_minutes(wall).div_euclid(ALBUM_MINUTES);
                self.single(show, ts, draw, None, Order::Listed)
            }
            _ => self.single(show, ts, 0, None, Order::Listed),
        }
    }

    fn available(&self, show: &Show) -> bool {
        match show {
            Show::Design { id } => self.cat.design_exists(id),
            Show::Album { id } => {
                !self.album(id, false).is_empty()
                    || Memories::of(id).is_some() && !self.album(ALBUM_ALL, false).is_empty()
            }
            Show::Photo { name } => {
                let has = |id| self.album(id, false).iter().any(|k| &k.name == name);
                has(ALBUM_ALL) || has("bundled")
            }
            Show::Playlist { .. } => false,
        }
    }

    /// `draw` zählt die Wechsel dieses Eintrags, `slot` ist sein Platz in der Playlist.
    fn single(&self, show: &Show, ts: Timestamp, draw: i64, slot: Option<Slot<'_>>, order: Order) -> Option<Shown> {
        let plain = |t: Target| Some((t, Say::default()));
        if let Show::Album { id } = show {
            if let Some(m) = Memories::of(id) {
                let photos = self.album(id, false);
                let fit = memories(&photos, &ts.to_zoned(self.tz.clone()));
                if fit.is_empty() {
                    let gone = self.album(m.spare, false).is_empty();
                    let spare = Show::Album { id: if gone { ALBUM_ALL } else { m.spare }.into() };
                    return self.single(&spare, ts, draw, slot, order);
                }
                let i = match slot {
                    Some(slot) => {
                        let all = self.added(id, slot, &photos);
                        let added: Vec<_> = fit.iter().map(|(i, _)| all[*i]).collect();
                        fresh_first(&added, draw, 0, |n, draw| self.index(id, draw, n, Order::Shuffle))
                    }
                    None => self.index(id, draw, fit.len(), Order::Shuffle),
                };
                let (i, line) = &fit[i];
                let line = if m.line { line.clone() } else { Say::default() };
                return Some((Target::Photo(photos[*i].name.clone()), line));
            }
            let photos = self.album(id, order == Order::Date);
            if photos.is_empty() {
                return None;
            }
            let i = match (order, slot) {
                (Order::Shuffle, Some(slot)) => {
                    let added = self.added(id, slot, &photos);
                    fresh_first(&added, draw, 0, |n, draw| self.index(id, draw, n, order))
                }
                _ => self.index(id, draw, photos.len(), order),
            };
            return plain(Target::Photo(photos[i].name.clone()));
        }
        if !self.available(show) {
            return None;
        }
        match show {
            Show::Design { id } => plain(Target::Design(id.clone())),
            Show::Photo { name } => plain(Target::Photo(name.clone())),
            _ => None,
        }
    }

    /// Durchgang des Hinzufügens je Foto. Was vor dem Wechsel zu diesem
    /// Eintrag kam, zählt noch zum vorigen und ist damit gleich dran.
    fn added(&self, id: &str, (list, n, item): Slot<'_>, photos: &[PhotoKey]) -> Rc<Vec<(i64, i64)>> {
        let key = (format!("{id}\n{}", list.id), n as i64, item);
        if let Some(added) = self.added.borrow().get(&key) {
            return added.clone();
        }
        let len = n as i64;
        let of = |k: &PhotoKey| {
            let round = wall_minutes(self.tz.to_datetime(k.uploaded_at)).div_euclid(period(list));
            let draw = round.div_euclid(len);
            let turn = (draw * len..=round).any(|r| self.index(&list.id, r, n, list.order) == item);
            (draw - i64::from(!turn), k.uploaded_at.as_millisecond())
        };
        let added = Rc::new(photos.iter().map(of).collect());
        self.added.borrow_mut().entry(key).or_insert(added).clone()
    }

    fn album(&self, id: &str, by_date: bool) -> Rc<Vec<PhotoKey>> {
        self.albums
            .borrow_mut()
            .entry((id.to_owned(), by_date))
            .or_insert_with(|| {
                let mut photos = self.cat.album(id);
                if by_date {
                    photos.sort_by(|a, b| {
                        let at = |k: &PhotoKey| k.taken_at.unwrap_or(k.uploaded_at);
                        at(a).cmp(&at(b)).then_with(|| a.name.cmp(&b.name))
                    });
                }
                Rc::new(photos)
            })
            .clone()
    }

    /// Wie [`rotation_index`], mit gemerkten Durchgängen.
    fn index(&self, seed: &str, round: i64, n: usize, order: Order) -> usize {
        if order != Order::Shuffle || n < 2 {
            return rotation_index(seed, round, n, order);
        }
        let len = n as i64;
        let cycle = round.div_euclid(len);
        let p = self
            .shuffles
            .borrow_mut()
            .entry((seed.to_owned(), cycle, n))
            .or_insert_with(|| Rc::new(permutation(seed, cycle, n)))
            .clone();
        p[round.rem_euclid(len) as usize]
    }
}

/// Was jetzt gezeigt wird.
///
/// Ein `Override` ohne `until` gilt hier unbegrenzt; sein Ende liefert
/// [`crate::override_until`]. Die Pause (`Hold`) ändert das Ergebnis nicht,
/// sie bedeutet nur: Bild stehen lassen.
pub fn resolve(
    plan: &Plan,
    ov: Option<&Override>,
    now: &Zoned,
    active: Option<&str>,
    cat: &dyn Catalog,
) -> Resolved {
    Resolver::new(plan, active, cat, now.time_zone()).at(ov, now.timestamp(), now.datetime())
}
