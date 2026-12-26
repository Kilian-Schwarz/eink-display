//! Auflösung nach Vertrag 4.1: Jetzt anzeigen, Anlass, Wochenplan, Standard,
//! eingebautes Bild.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use eink_core::{
    Catalog, Order, Override, OverrideShow, PhotoKey, Plan, Playlist, Reason, Resolved, Show,
    Target, ALBUM_ALL,
};
use jiff::civil::DateTime;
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

type Albums = HashMap<(String, bool), Rc<Vec<PhotoKey>>>;
/// Gemischte Reihenfolge je Kennung, Durchgang und Länge.
type Shuffles = HashMap<(String, i64, usize), Rc<Vec<usize>>>;

/// Vorbereiteter Plan. Merkt sich die Alben, weil der Speicher bei jeder
/// Nachfrage den Bilderordner liest.
pub(crate) struct Resolver<'a> {
    pub plan: &'a Plan,
    active: Option<&'a str>,
    cat: &'a dyn Catalog,
    /// Aktive Einträge in Vorrangfolge: erst Anlässe, dann Wochenplan.
    pub entries: Vec<(usize, Window)>,
    albums: RefCell<Albums>,
    shuffles: RefCell<Shuffles>,
}

impl<'a> Resolver<'a> {
    pub(crate) fn new(plan: &'a Plan, active: Option<&'a str>, cat: &'a dyn Catalog) -> Self {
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
            entries,
            albums: RefCell::default(),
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
                if let Some(target) = self.target(show, wall) {
                    return Resolved {
                        target,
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
            if let Some(target) = self.target(&entry.show, wall) {
                let id = entry.id.clone();
                let reason = if window.dates.is_some() {
                    Reason::Occasion { entry: id }
                } else {
                    Reason::Weekly { entry: id }
                };
                return Resolved { target, reason };
            }
        }
        let default = self
            .plan
            .default
            .as_ref()
            .and_then(|s| self.target(s, wall))
            .or_else(|| {
                let id = self.active?;
                self.cat
                    .design_exists(id)
                    .then(|| Target::Design(id.to_owned()))
            });
        match default {
            Some(target) => Resolved {
                target,
                reason: Reason::Default,
            },
            None => Resolved {
                target: Target::Builtin,
                reason: Reason::Fallback,
            },
        }
    }

    /// `None`: nichts zu zeigen, der Eintrag wird übersprungen.
    fn target(&self, show: &Show, wall: DateTime) -> Option<Target> {
        match show {
            Show::Playlist { id } => {
                let list = self.playlist(id)?;
                let items: Vec<&Show> = list.items.iter().filter(|s| self.available(s)).collect();
                if items.is_empty() {
                    return None;
                }
                let n = items.len();
                let round = wall_minutes(wall).div_euclid(period(list));
                let item = items[self.index(&list.id, round, n, list.order)];
                // Ein Album liefert bei jedem Durchgang sein nächstes Foto.
                self.single(item, round.div_euclid(n as i64), list.order)
            }
            Show::Album { .. } => self.single(
                show,
                wall_minutes(wall).div_euclid(ALBUM_MINUTES),
                Order::Listed,
            ),
            _ => self.single(show, 0, Order::Listed),
        }
    }

    fn available(&self, show: &Show) -> bool {
        match show {
            Show::Design { id } => self.cat.design_exists(id),
            Show::Album { id } => !self.album(id, false).is_empty(),
            Show::Photo { name } => self.album(ALBUM_ALL, false).iter().any(|k| &k.name == name),
            Show::Playlist { .. } => false,
        }
    }

    fn single(&self, show: &Show, draw: i64, order: Order) -> Option<Target> {
        if let Show::Album { id } = show {
            let photos = self.album(id, order == Order::Date);
            if photos.is_empty() {
                return None;
            }
            let i = self.index(id, draw, photos.len(), order);
            return Some(Target::Photo(photos[i].name.clone()));
        }
        if !self.available(show) {
            return None;
        }
        match show {
            Show::Design { id } => Some(Target::Design(id.clone())),
            Show::Photo { name } => Some(Target::Photo(name.clone())),
            _ => None,
        }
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
    Resolver::new(plan, active, cat).at(ov, now.timestamp(), now.datetime())
}
