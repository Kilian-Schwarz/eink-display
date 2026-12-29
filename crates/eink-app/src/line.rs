//! Der Faden `panel` samt Auswahl des Displays: erkennen, Testbild, Antwort
//! eines Menschen. [`Bench`] trennt den Ablauf vom echten Display.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use eink_core::ports::PortError;
use eink_core::*;
use eink_panel::{Unknown, Verdict};

use crate::detect::{judge, Known};
use crate::engine::Msg;
use crate::malen::{Brett, Gang, Takt};
use crate::panel::{self, How, PanelPort, PngFile};
use crate::seconds::{Pace, Plan, Progress, Run};
use crate::watchdog::Beat;

const RETRY: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(5)];
const LOOK_AGAIN: Duration = Duration::from_secs(3600);
/// Länger verlangt der Treiber nach einem Bild von Hand nicht.
const MAX_REST: Duration = Duration::from_secs(40);

/// Länger dauert kein Auftrag, auch nicht Pause, Testbild und Farbbild.
pub const BUSY: Duration = Duration::from_secs(300);

pub type Answer = Result<PanelFound, PortError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Detect,
    /// Testbild mit dem gewählten Treiber.
    Choose(&'static str),
    /// Antwort auf "Ist das Testbild zu sehen?".
    Confirm(bool),
}

pub enum PanelJob {
    Show(Arc<Frame>, How, bool),
    /// Uhr mit Sekunden. Jeder andere Auftrag beendet sie nach dem laufenden Takt.
    Ticks(Plan),
    /// Live malen, bis die Malfläche ein ganzes Bild oder eine Pause braucht.
    Malen(Arc<Brett>),
    /// Neue Striche liegen bereit. Beendet nichts.
    Weiter,
    /// Nur aufhören. Kommt es zu spät, bedeutet es nichts.
    Halt,
    /// Wer fragt, bekommt das Ergebnis; die Engine erfährt es in jedem Fall.
    Ask(Ask, Option<Sender<Answer>>),
}

/// Woran das Display hängt.
pub trait Bench: Send {
    type Port: PanelPort;
    /// Befund und Fingerabdruck. Lässt das Bild stehen.
    fn detect(&mut self) -> Result<(Verdict, Option<String>), String>;
    fn open(&mut self, r: &PanelRecord, last_full: Option<jiff::Timestamp>, now: jiff::Timestamp) -> Result<Self::Port, String>;
}

#[cfg(target_os = "linux")]
pub struct Hardware;

#[cfg(target_os = "linux")]
impl Bench for Hardware {
    type Port = panel::Epd<eink_panel::LinuxTransport>;

    fn detect(&mut self) -> Result<(Verdict, Option<String>), String> {
        let (probe, d) = eink_panel::LinuxTransport::open()
            .and_then(|mut t| eink_panel::detect(&mut t))
            .map_err(|e| e.to_string())?;
        log::info!("Display: {:?} ({})", d.verdict, d.evidence.join("; "));
        Ok((d.verdict, probe.fingerprint()))
    }

    fn open(&mut self, r: &PanelRecord, last_full: Option<jiff::Timestamp>, now: jiff::Timestamp) -> Result<Self::Port, String> {
        use eink_panel::{LinuxTransport, Panel, Source};
        let model = panel::model(&r.display_type).ok_or("unknown display")?;
        let mut p = Panel::with_transport(model, LinuxTransport::open().map_err(|e| e.to_string())?);
        match r.gray4 {
            Some(Gray4Source::Registers) => p.set_source(Source::Registers),
            Some(Gray4Source::Memory) | None => p.set_source(Source::Auto),
        }
        if let Some(t) = last_full {
            p.restore_last_full(t.into(), now.into());
        }
        Ok(panel::Epd::new(p))
    }
}

/// Spielt ein Display, das sich nicht zu erkennen gibt; Bilder als PNG.
pub struct PngBench(pub PathBuf, pub Unknown);

impl Bench for PngBench {
    type Port = PngFile;

    fn detect(&mut self) -> Result<(Verdict, Option<String>), String> {
        Ok((Verdict::Unknown(self.1), Some("png".into())))
    }

    fn open(&mut self, r: &PanelRecord, _: Option<jiff::Timestamp>, _: jiff::Timestamp) -> Result<PngFile, String> {
        let model = panel::model(&r.display_type).ok_or("unknown display")?;
        PngFile::new(&self.0, model).map_err(|e| format!("{}: {e}", self.0.display()))
    }
}

/// Zeit und Kanal während des Sekundentakts.
struct Between<'a> {
    clock: &'a dyn Clock,
    rx: &'a Receiver<PanelJob>,
    next: &'a mut Option<PanelJob>,
    tx: &'a Sender<Msg>,
    beat: &'a Beat,
}

impl Pace for Between<'_> {
    fn now(&self) -> jiff::Timestamp {
        self.clock.now()
    }

    fn rest(&mut self, d: Duration) -> bool {
        if self.next.is_some() {
            return false;
        }
        match self.rx.recv_timeout(d) {
            Err(RecvTimeoutError::Timeout) => true,
            Err(RecvTimeoutError::Disconnected) => false,
            Ok(PanelJob::Weiter) => true,
            Ok(job) => {
                *self.next = Some(job);
                false
            }
        }
    }

    fn report(&mut self, p: Progress) {
        self.beat.busy(BUSY);
        let _ = self.tx.send(Msg::Ticked(p));
    }
}

impl Takt for Between<'_> {
    fn mono(&self) -> Duration {
        self.clock.mono()
    }

    fn rast(&mut self, d: Duration) -> bool {
        self.rest(d)
    }

    fn lebt(&mut self) {
        self.beat.busy(BUSY);
        let _ = self.tx.send(Msg::Malen);
    }
}

struct Line<B: Bench> {
    bench: B,
    store: Store,
    clock: Arc<dyn Clock>,
    port: Option<B::Port>,
    fingerprint: Option<String>,
    chosen: Option<&'static str>,
    /// Auch Testbilder, die in `state.json` nicht vorkommen.
    last_full: Option<jiff::Timestamp>,
}

impl<B: Bench> Line<B> {
    fn open(&mut self, r: &PanelRecord) -> Result<(), String> {
        // Erst loslassen: Die Leitungen lassen sich nur einmal öffnen.
        self.port = None;
        let last = self.store.state().last_full.max(self.last_full);
        self.port = Some(self.bench.open(r, last, self.clock.now())?);
        Ok(())
    }

    fn show(&mut self, f: &Frame, how: How, manual: bool) -> Result<Refreshed, PanelError> {
        let port = self.port.as_mut().ok_or_else(|| PanelError::Hardware("no display found".into()))?;
        let r = port.show(f, how, manual);
        if matches!(r, Ok(Refreshed::Full)) {
            self.last_full = Some(self.clock.now());
        }
        r
    }

    fn detect(&mut self) -> PanelFound {
        self.port = None;
        self.chosen = None;
        let mut found = PanelFound::NoHardware;
        for pause in RETRY.iter().map(Some).chain([None]) {
            let verdict = match self.bench.detect() {
                Ok((verdict, fingerprint)) => {
                    self.fingerprint = fingerprint;
                    verdict
                }
                Err(e) => {
                    log::warn!("display detection: {e}");
                    Verdict::Unknown(Unknown::NotReady)
                }
            };
            let (raw, record) = (self.store.raw_settings(), self.store.panel_record());
            let known = Known {
                choice: self.store.prefs().panel_type,
                record: record.as_ref(),
                raw: &raw,
            };
            let judge = |v| judge(v, self.fingerprint.clone(), &known, self.clock.now());
            found = judge(&verdict);
            // Es ist bereit, antwortet aber jedes Mal anders: So kann auch das
            // Farbdisplay aussehen, dessen Leseleitung niemand treibt.
            if pause.is_none() && verdict == Verdict::Unknown(Unknown::Unstable) {
                match judge(&Verdict::Unknown(Unknown::NoAnswer)) {
                    PanelFound::Ready(r) if r.display_type == settings::DISPLAY_7IN3_E => found = PanelFound::Ready(r),
                    _ => {}
                }
            }
            match (&found, pause) {
                (PanelFound::NoHardware, Some(p)) => thread::sleep(*p),
                _ => break,
            }
        }
        if let PanelFound::Ready(r) = &found {
            if let Err(e) = self.open(r) {
                log::error!("Display: {e}");
                self.store.count("panel_failed", 1);
                return PanelFound::NoHardware;
            }
        }
        found
    }

    fn test_image(&mut self, kind: &'static str) -> Result<(), String> {
        self.open(&self.record(kind))?;
        let screen = Screen::Notice {
            title: eink_core::say!(de: "Testbild", en: "Test picture"),
            lines: vec![eink_core::say!(de: "Ist dieser Text gut zu lesen?", en: "Is this text easy to read?")],
            qr: None,
        };
        let out = eink_render::render(&RenderInput {
            lang: self.store.settings().lang(),
            page: &Page::Screen(screen),
            at: &self.clock.now().to_zoned(jiff::tz::TimeZone::UTC),
            clock_ok: false,
            quiet: false,
            seconds: None,
            panel: &PanelProfile::new(settings::DisplayProfile::get(kind).base_mode()),
            sources: &crate::feeds::Feeds::new(self.store.clone()),
            media: &self.store,
        });
        let mut r = self.show(&out.frame, How::Full, true);
        if let Err(PanelError::TooSoon(wait)) = r {
            thread::sleep(wait.min(MAX_REST) + Duration::from_millis(200));
            r = self.show(&out.frame, How::Full, true);
        }
        r.map(drop).map_err(|e| e.to_string())
    }

    fn record(&self, kind: &str) -> PanelRecord {
        PanelRecord {
            version: 1,
            display_type: kind.into(),
            source: PanelSource::Confirmed,
            fingerprint: self.fingerprint.clone(),
            gray4: None,
            checked: self.clock.now(),
        }
    }

    /// Neuer Stand und Antwort für den Menschen.
    fn ask(&mut self, ask: Ask, before: &PanelFound) -> (PanelFound, Answer) {
        let found = match ask {
            Ask::Detect => self.detect(),
            Ask::Choose(kind) => match self.test_image(kind) {
                Ok(()) => {
                    self.chosen = Some(kind);
                    PanelFound::Confirm { suggested: kind.into() }
                }
                Err(e) => {
                    log::error!("test picture: {e}");
                    (self.port, self.chosen) = (None, None);
                    let reason = say!(de: "Das Testbild ließ sich nicht zeigen. Prüfe das Kabel.", en: "The test picture couldn’t be shown. Check the cable.");
                    let error = PortError::new(502, "panel_failed", reason.clone());
                    return (PanelFound::Choose { reason }, Err(error));
                }
            },
            Ask::Confirm(ok) => match (self.chosen.take(), ok) {
                (None, _) => {
                    let error = PortError::new(409, "not_chosen", say!(de: "Zeige zuerst ein Testbild.", en: "Show a test picture first."));
                    return (before.clone(), Err(error));
                }
                (Some(kind), true) => {
                    let r = self.record(kind);
                    match self.open(&r) {
                        Ok(()) => PanelFound::Ready(r),
                        Err(e) => {
                            log::error!("Display: {e}");
                            self.store.count("panel_failed", 1);
                            PanelFound::NoHardware
                        }
                    }
                }
                (Some(_), false) => {
                    self.port = None;
                    PanelFound::Choose { reason: say!(de: "Das Testbild war nicht zu sehen.", en: "The test picture wasn’t visible.") }
                }
            },
        };
        (found.clone(), Ok(found))
    }
}

pub fn run<B: Bench>(bench: B, store: Store, clock: Arc<dyn Clock>, rx: Receiver<PanelJob>, tx: Sender<Msg>, beat: Beat) {
    let mut line = Line { bench, store, clock, port: None, fingerprint: None, chosen: None, last_full: None };
    beat.busy(BUSY);
    let mut found = line.detect();
    let _ = tx.send(Msg::Found { found: found.clone(), real: true });
    let mut waiting = None;
    loop {
        beat.idle();
        let job = if let Some(job) = waiting.take() {
            job
        } else if found == PanelFound::NoHardware {
            match rx.recv_timeout(LOOK_AGAIN) {
                Ok(j) => j,
                Err(RecvTimeoutError::Timeout) => PanelJob::Ask(Ask::Detect, None),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match rx.recv() {
                Ok(j) => j,
                Err(_) => return,
            }
        };
        beat.busy(BUSY);
        let message = match job {
            PanelJob::Show(f, how, manual) => {
                let begin = Instant::now();
                let r = line.show(&f, how, manual);
                log::info!("panel: {r:?} after {:.1} s", begin.elapsed().as_secs_f32());
                Msg::PanelDone(r)
            }
            PanelJob::Halt | PanelJob::Weiter => continue,
            PanelJob::Malen(brett) => {
                let clock = line.clock.clone();
                let pace = Between { clock: &*clock, rx: &rx, next: &mut waiting, tx: &tx, beat: &beat };
                Msg::MalenDone(match line.port.as_mut() {
                    Some(port) => port.ticks(&mut Gang::new(brett, pace)),
                    None => Err(PanelError::Hardware("no display found".into())),
                })
            }
            PanelJob::Ticks(plan) => {
                let clock = line.clock.clone();
                let pace = Between { clock: &*clock, rx: &rx, next: &mut waiting, tx: &tx, beat: &beat };
                let mut run = Run::new(plan, pace);
                let r = match line.port.as_mut() {
                    Some(port) => port.ticks(&mut run),
                    None => Err(PanelError::Hardware("no display found".into())),
                };
                Msg::TicksDone(run.progress(), r)
            }
            PanelJob::Ask(ask, reply) => {
                let (new, answer) = line.ask(ask, &found);
                let changed = new != found;
                found = new;
                if let Some(reply) = reply {
                    let _ = reply.send(answer);
                }
                if !changed && ask != Ask::Detect {
                    continue;
                }
                Msg::Found { found: found.clone(), real: true }
            }
        };
        if tx.send(message).is_err() {
            return;
        }
    }
}
