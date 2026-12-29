//! Live malen aus Sicht der Engine: Der Plan ruht, solange eine Sitzung läuft.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use eink_core::malen::{album, Grund, Malstand};
use eink_core::ports::PortError;
use eink_core::{say, Album, Change, Frame, PanelError, PanelMode, PhotoExtra, RefreshKind, Say};

use super::{lock, warn, Busy, Core, Job, Since, MAX_SLEEP, RETRY};
use crate::decide::MANUAL_GAP;
use crate::malen::{entwurf, Brett, Sitzung};
use crate::panel::How;

/// Entwurf und Zähler höchstens so oft auf die Karte.
const SICHERN: Duration = Duration::from_secs(30);
/// So oft sieht die Engine während des Malens nach.
const SCHAUEN: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct Malen {
    /// Am Display läuft ein Durchgang nach dem anderen; `true` = Ende bestellt.
    pub(super) lauf: Option<bool>,
    /// Ein ganzes Bild der Malfläche ist unterwegs.
    voll: bool,
    nachgesehen: bool,
    gesichert: Duration,
}

fn belegt() -> PortError {
    PortError::new(409, "malt_schon", say!(de: "Gerade malt jemand.", en: "Someone is painting right now."))
}

pub fn base64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

impl Core {
    fn brett(&self) -> Arc<Brett> {
        self.shared.malen.clone()
    }

    fn malen_tag(&self) {
        let tag = self.clock.now().to_zoned(self.tz()).date().to_string();
        self.shared.malen.innen().tag(&tag, self.store.dir());
    }

    pub(super) fn malen_anfangen(&mut self, auf: Grund) -> Result<Malstand, PortError> {
        let brett = self.brett();
        let mono = self.clock.mono();
        if self.setup.is_none() {
            return Err(PortError::new(409, "kein_display", say!(de: "Das Display ist noch nicht bereit.", en: "The display isn’t ready yet.")));
        }
        if self.screen.is_some() {
            return Err(PortError::new(409, "kein_display", say!(de: "Gerade steht eine Meldung auf dem Display.", en: "A message is on the display right now.")));
        }
        if brett.innen().sitzung.is_some() {
            return Err(belegt());
        }
        self.malen.nachgesehen = false;
        self.malen_alt();
        if entwurf(self.store.dir()).is_file() {
            // Das vorige Bild ließ sich noch nicht ablegen; ein neues würde es überschreiben.
            return Err(PortError::new(507, "kein_platz", say!(de: "Auf dem Rahmen ist kein Platz mehr. Lösche zuerst ein paar Fotos.", en: "The frame is full. Delete a few photos first.")));
        }
        self.malen_tag();
        let farbe = self.profile(None).mode == PanelMode::Color6;
        let mode = if farbe { PanelMode::Color6 } else { PanelMode::Mono };
        let frame = match auf {
            Grund::Leer => Frame::filled(800, 480, mode, 1),
            Grund::Bild => self.malen_grund(mode)?,
        };
        let real = self.setup.as_ref().is_some_and(|s| s.real);
        let id = eink_tunnel::login::random::<16>().map(|b| eink_tunnel::login::hex(&b)).map_err(|_| PortError::unavailable())?;
        let mut s = Sitzung::neu(id.clone(), frame, !farbe && real, self.profile(None).rotate180, mono);
        let bild = base64(&s.laden());
        let mut innen = brett.innen();
        innen.sitzung = Some(s);
        innen.letztes = None;
        self.malen.gesichert = mono;
        if self.failures == 0 {
            // Die galt dem Plan.
            self.wait_until = None;
        }
        Ok(Malstand { bild: Some(bild), ..innen.stand(Some(&id), mode, mono) })
    }

    /// Das gezeigte Bild ohne Zwischentöne: Teilbilder können nur Schwarz und Weiß.
    fn malen_grund(&self, mode: PanelMode) -> Result<Frame, PortError> {
        let nichts = || PortError::new(409, "kein_bild", say!(de: "Auf diesem Bild kannst du nicht malen. Nimm die leere Fläche.", en: "You can’t paint on this picture. Use the blank canvas."));
        // Ein WLAN-Code käme sonst als Foto ins Album.
        if self.private || self.mirror.is_some() {
            return Err(nichts());
        }
        if let Some(f) = self.shown.as_ref().filter(|f| f.mode == mode) {
            return Ok((**f).clone());
        }
        let page = self.page.as_ref().map(|r| self.page_of(&r.target)).ok_or_else(nichts)?;
        let z = self.clock.now().to_zoned(self.tz());
        Ok(self.draw_mono(&page, &z).frame)
    }

    /// Bild eines früheren Laufs, der kein Ende fand.
    fn malen_alt(&mut self) {
        if !std::mem::replace(&mut self.malen.nachgesehen, true) && entwurf(self.store.dir()).is_file() {
            log::info!("painting: picture from before the restart goes to the album");
            self.malen_behalten();
        }
    }

    /// Der Entwurf wird ein Foto im Album. Scheitert das, bleibt er liegen.
    fn malen_behalten(&mut self) -> Option<String> {
        let datei = entwurf(self.store.dir());
        let now = self.clock.now();
        let stamm = format!("gemalt-{}", now.to_zoned(self.tz()).strftime("%Y%m%d-%H%M%S"));
        let mut name = String::new();
        let extra = PhotoExtra { taken_at: Some(now), ..PhotoExtra::default() };
        // Ohne gestellte Uhr kann es den Namen schon geben.
        let abgelegt = (0..100).find_map(|n| {
            name = if n == 0 { format!("{stamm}.png") } else { format!("{stamm}-{n}.png") };
            match self.store.take_photo(&name, &datei, &extra, now) {
                Ok(false) => None,
                r => Some(r),
            }
        });
        if !matches!(abgelegt, Some(Ok(_))) {
            log::error!("painting not stored: {abgelegt:?}");
            return None;
        }
        let Say { de, en } = album();
        let neu = album().get(self.lang()).to_string();
        let r = self.store.edit_photos(|b| {
            if let Some(a) = b.albums.iter_mut().find(|a| a.name == de || a.name == en) {
                a.photos.push(name.clone());
            } else {
                let id = format!("a-{:x}-g", now.as_millisecond());
                b.albums.push(Album { id, name: neu, photos: vec![name.clone()] });
            }
        });
        warn(r);
        let _ = std::fs::remove_file(datei);
        self.thumbs_changed(&Change::Photos);
        self.next = None;
        Some(name)
    }

    /// `None`: Niemand malt, der Plan gilt.
    pub(super) fn malen_turn(&mut self) -> Option<Duration> {
        let brett = self.brett();
        let mono = self.clock.mono();
        self.malen_alt();
        if brett.innen().sitzung.is_none() && self.malen.lauf.is_none() {
            return None;
        }
        self.malen_tag();
        if self.clockwork.running.is_some() {
            return Some(self.halt());
        }
        let ende = {
            let mut innen = brett.innen();
            innen.sitzung.as_mut().is_some_and(|s| {
                if s.ende.is_none() && (s.vorbei(mono) || self.screen.is_some()) {
                    s.ende = Some(true);
                }
                s.ende.is_some()
            })
        };
        if ende {
            self.malen_halt();
        }
        if self.busy.is_some() || self.malen.lauf.is_some() {
            self.malen_sichern(false);
            return Some(SCHAUEN);
        }
        if ende {
            self.malen_ende();
            return None;
        }
        self.malen_sichern(false);
        if let Some(at) = self.wait_until.filter(|at| mono < *at) {
            return Some(SCHAUEN.min(at - mono));
        }
        let mut innen = brett.innen();
        let heute = innen.heute();
        let s = innen.sitzung.as_mut()?;
        if s.braucht_voll(heute, mono) {
            let left = self.last_full.map_or(Duration::ZERO, |t| MANUAL_GAP.saturating_sub(t.elapsed(mono)));
            if !left.is_zero() {
                return Some(SCHAUEN.min(left));
            }
            s.voll_los();
            let frame = Arc::new(s.frame());
            drop(innen);
            self.wait_until = None;
            self.malen.voll = true;
            self.jobs.push(Job::Show { frame: frame.clone(), how: How::Full, manual: true });
            self.busy = Some(Busy { frame, page: self.page.clone(), private: false, save: false, still: None, data: Vec::new(), shot: None, rest: false, atlas: None });
            return Some(MAX_SLEEP);
        }
        if s.bereit(heute, mono) {
            self.malen.lauf = Some(false);
            drop(innen);
            self.jobs.push(Job::Malen(brett.clone()));
        }
        Some(SCHAUEN)
    }

    /// Nach jedem ganzen Bild, auch wenn es keins der Malfläche war.
    pub(super) fn malen_voll(&mut self) {
        if std::mem::take(&mut self.malen.voll) {
            let ok = self.known && self.wait_until.is_none();
            if let Some(s) = &mut self.shared.malen.innen().sitzung {
                s.voll_fertig(ok, self.clock.mono());
            }
        }
    }

    pub(super) fn malen_halt(&mut self) {
        if self.malen.lauf == Some(false) {
            self.malen.lauf = Some(true);
            self.jobs.push(Job::Halt);
        }
    }

    /// Verschleiß und gezeigtes Bild nachtragen.
    pub(super) fn malen_zaehlen(&mut self) {
        let brett = self.brett();
        let mut innen = brett.innen();
        let n = std::mem::take(&mut innen.ungezaehlt);
        let Some(frame) = innen.sitzung.as_ref().filter(|_| n > 0).map(|s| Arc::new(s.frame())) else { return };
        drop(innen);
        let now = self.clock.now();
        self.shown = Some(frame.clone());
        lock(&self.shared.view).shown = Some(frame);
        self.unsaved = true;
        self.partials = self.partials.saturating_add(n);
        self.last_partial = Some(Since { mono: self.clock.mono(), before: Duration::ZERO });
        self.last_partial_at = Some(now);
        self.wear.record(RefreshKind::Partial, n, &now.to_zoned(self.tz()));
        self.wear_unsaved = true;
    }

    pub(super) fn malen_done(&mut self, r: std::result::Result<(), PanelError>) {
        self.malen.lauf = None;
        self.malen_zaehlen();
        let Err(e) = r else { return };
        log::error!("painting: {e}");
        if let Some(s) = &mut self.shared.malen.innen().sitzung {
            s.voll_fertig(false, self.clock.mono());
        }
        self.shown = None;
        self.known = false;
        self.failures += 1;
        self.error = Some(e.say());
        self.wait_until = Some(self.clock.mono() + RETRY[0]);
    }

    pub(super) fn malen_sichern(&mut self, sofort: bool) {
        let mono = self.clock.mono();
        if !sofort && mono.saturating_sub(self.malen.gesichert) < SICHERN {
            return;
        }
        self.malen.gesichert = mono;
        if self.shared.malen.innen().sitzung.is_some() {
            self.malen_zaehlen();
            if self.wear_unsaved && (sofort || mono.saturating_sub(self.wear_saved) >= super::SECONDS_FLUSH) {
                self.save_wear(false);
            }
        }
        let r = self.shared.malen.innen().sichern(self.store.dir());
        warn(r);
    }

    /// Zurück zum Plan, immer mit einem ganzen Bild.
    fn malen_ende(&mut self) {
        let behalten = self.shared.malen.innen().sitzung.as_ref().is_some_and(|s| s.gemalt && s.ende == Some(true));
        self.malen_sichern(true);
        let foto = if behalten {
            self.malen_behalten()
        } else {
            let _ = std::fs::remove_file(entwurf(self.store.dir()));
            None
        };
        let mut innen = self.shared.malen.innen();
        innen.sitzung = None;
        innen.letztes = foto;
        drop(innen);
        (self.shown, self.known) = (None, false);
        (self.shown_still, self.held) = (None, None);
        self.dirty = true;
        self.manual = true;
        self.rested = false;
    }
}
