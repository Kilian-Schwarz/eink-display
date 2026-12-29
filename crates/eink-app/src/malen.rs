//! Live malen: die Malfläche einer Sitzung und der Lauf, der neue Striche als
//! Teilbilder ans Display gibt. Was sich während eines Durchgangs ansammelt,
//! ist eine einzige Fläche, eine Warteschlange gibt es nicht.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eink_core::malen::{Malstand, Schritt, BREITE, HOEHE};
use eink_core::ports::PortError;
use eink_core::{say, Frame, Look, PanelMode};
use eink_panel::{Phase, Tick, Ticker, Window};
use serde::{Deserialize, Serialize};

/// So viele Schritte lassen sich zurücknehmen, ältere werden Teil des Bilds.
pub const ZURUECK: usize = 50;
/// Weglänge eines Strichs in Punkten und Zahl seiner Punkte: Danach beginnt ein neuer.
const WEG: u32 = 40_000;
const PUNKTE: usize = 4_000;
/// Weglänge einer Nachricht. Von Hand kommt in einer Sekunde kein Zehntel zusammen.
const WEG_JE_NACHRICHT: u32 = 60_000;

/// Teilbilder je Sitzung und Tag. Belegt sind 1.000.000 Bilder oder 5 Jahre
/// (panel-capabilities.md, [B1]). Jede Woche ein Tag am Anschlag sind in fünf
/// Jahren 260 x 3000 = 780.000. Eine Sitzung ist die Hälfte davon, bei rund
/// 0,6 s je Teilbild eine Viertelstunde ohne Absetzen.
pub const JE_SITZUNG: u32 = 1500;
pub const JE_TAG: u32 = 3000;
/// Auffrischen gegen Schatten: ab 5 Teilbildern (Good Display [B3 B6]) in der
/// nächsten Pause, frühestens 180 s nach dem letzten ganzen Bild [B2 B3].
const FRISCH_AB: u32 = 5;
const FRISCH_ABSTAND: Duration = Duration::from_secs(180);
const FRISCH_PAUSE: Duration = Duration::from_secs(15);
/// Ohne Pause wie die Uhr mit Sekunden: nach 600 Teilbildern oder 10 Minuten,
/// aber erst, wenn der Stift abgesetzt ist. Bei 900 auch ohne das.
const FRISCH_SPAET: (u32, Duration) = (600, Duration::from_secs(600));
const FRISCH_IMMER: u32 = 900;
/// Ohne neue Punkte gilt der Stift als abgesetzt.
const STIFT: Duration = Duration::from_secs(2);
/// So lange bleibt das Display für den nächsten Strich bereit.
const BEREIT: Duration = Duration::from_secs(30);
/// Ohne neuen Strich endet die Sitzung, ohne Lebenszeichen früher.
pub const RUHE: Duration = Duration::from_secs(5 * 60);
pub const WEG_WAR: Duration = Duration::from_secs(3 * 60);

/// Schwarz, Weiß, Gelb, Rot, Blau, Grün im behaltenen Foto. `tests/malen.rs`
/// prüft, dass daraus am Display wieder genau das Gemalte wird.
const FOTOFARBEN: [u8; 18] = [0, 0, 0, 255, 255, 255, 255, 230, 0, 200, 0, 0, 0, 80, 230, 0, 150, 60];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Flaeche {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

const ALLES: Flaeche = Flaeche { x0: 0, y0: 0, x1: BREITE, y1: HOEHE };

fn dazu(alt: Option<Flaeche>, neu: Option<Flaeche>) -> Option<Flaeche> {
    match (alt, neu) {
        (Some(a), Some(b)) => Some(Flaeche { x0: a.x0.min(b.x0), y0: a.y0.min(b.y0), x1: a.x1.max(b.x1), y1: a.y1.max(b.y1) }),
        (a, b) => a.or(b),
    }
}

#[derive(Debug)]
enum Getan {
    Strich { f: u8, d: u8, p: Vec<(i16, i16)>, weg: u32 },
    Leeren,
}

fn kappen(v: i16, max: i32) -> i16 {
    // Knapp außerhalb darf ein dicker Stift noch hineinragen.
    i32::from(v).clamp(-60, max + 60) as i16
}

fn strecke(a: (i16, i16), b: (i16, i16)) -> u32 {
    let (dx, dy) = (i32::from(b.0) - i32::from(a.0), i32::from(b.1) - i32::from(a.1));
    dx.unsigned_abs().max(dy.unsigned_abs())
}

/// Runder Stift entlang einer Strecke.
fn linie(px: &mut [u8], a: (i16, i16), b: (i16, i16), d: u8, f: u8) -> Option<Flaeche> {
    let r2 = i32::from(d) * i32::from(d);
    let r = i32::from(d) / 2;
    let schritte = (strecke(a, b) as i32 / (r / 4).max(1)).max(1);
    let (ax, ay, bx, by) = (i32::from(a.0), i32::from(a.1), i32::from(b.0), i32::from(b.1));
    let halb: Vec<i32> = (-r..=r).map(|y| f64::from((r2 - 4 * y * y).max(0)).sqrt() as i32 / 2).collect();
    for i in 0..=schritte {
        let (x, y) = (ax + (bx - ax) * i / schritte, ay + (by - ay) * i / schritte);
        for (zeile, h) in (y - r..).zip(&halb) {
            let (von, bis) = ((x - h).max(0), (x + h + 1).min(BREITE));
            if (0..HOEHE).contains(&zeile) && von < bis {
                px[(zeile * BREITE + von) as usize..(zeile * BREITE + bis) as usize].fill(f);
            }
        }
    }
    let k = Flaeche { x0: (ax.min(bx) - r).max(0), y0: (ay.min(by) - r).max(0), x1: (ax.max(bx) + r + 1).min(BREITE), y1: (ay.max(by) + r + 1).min(HOEHE) };
    (k.x0 < k.x1 && k.y0 < k.y1).then_some(k)
}

impl Getan {
    fn malen(&self, px: &mut [u8]) {
        match self {
            Getan::Leeren => px.fill(1),
            Getan::Strich { f, d, p, .. } => {
                for (i, b) in p.iter().enumerate() {
                    linie(px, p[i.saturating_sub(1)], *b, *d, *f);
                }
            }
        }
    }
}

pub struct Sitzung {
    pub id: String,
    pub mode: PanelMode,
    kann_live: bool,
    gedreht: bool,
    /// Alles, was sich nicht mehr zurücknehmen lässt, und der jetzige Stand.
    grund: Vec<u8>,
    px: Vec<u8>,
    getan: VecDeque<Getan>,
    nr: u32,
    stift: bool,
    /// Auf dem Display fehlt noch, seit wann.
    offen: Option<Flaeche>,
    offen_seit: Duration,
    /// Gerade unterwegs.
    fenster: Option<Flaeche>,
    warte: Duration,
    bewegt: Duration,
    gehoert: Duration,
    /// Etwas gemalt, das noch nicht gesichert ist, und überhaupt etwas.
    pub ungesichert: bool,
    pub gemalt: bool,
    teile: u32,
    /// Seit dem letzten ganzen Bild und wann das war.
    seit_voll: u32,
    voll: Option<Duration>,
    zeigen: bool,
    pub zeichnet: bool,
    /// Ende gewünscht: behalten?
    pub ende: Option<bool>,
}

impl Sitzung {
    pub fn neu(id: String, frame: Frame, kann_live: bool, gedreht: bool, now: Duration) -> Self {
        let mut px = frame.pixels;
        if gedreht {
            px.reverse();
        }
        Sitzung {
            id, mode: frame.mode, kann_live, gedreht,
            grund: px.clone(), px,
            getan: VecDeque::new(), nr: 0, stift: false,
            offen: None, offen_seit: now, fenster: None, warte: Duration::ZERO,
            bewegt: now, gehoert: now,
            ungesichert: false, gemalt: false,
            teile: 0, seit_voll: 0, voll: None, zeigen: false, zeichnet: false, ende: None,
        }
    }

    fn weiter(&mut self, k: Option<Flaeche>, now: Duration) {
        if self.offen.is_none() {
            self.offen_seit = now;
        }
        self.offen = dazu(self.offen, k);
    }

    /// Übernimmt Nachricht `nr`. Schon bekannte zählen nicht noch einmal, eine
    /// Lücke nimmt nichts an: Dann holt die Oberfläche den Gesamtstand.
    pub fn schritte(&mut self, nr: u32, schritte: &[Schritt], now: Duration) -> Result<(), PortError> {
        self.gehoert = now;
        if nr == self.nr && nr > 0 {
            return Ok(());
        }
        if nr != self.nr + 1 {
            return Err(PortError::new(409, "malen_luecke", say!(de: "Ein Stück fehlt. Das Bild wird neu geladen.", en: "A piece is missing. The picture is being reloaded.")));
        }
        let zu_viel = |s: &Schritt| !matches!(s, Schritt::Strich { f, .. } if usize::from(*f) < self.mode.levels() as usize) && matches!(s, Schritt::Strich { .. });
        let mut weg = 0;
        for s in schritte {
            if let Schritt::Strich { p, .. } = s {
                let q: Vec<_> = p.as_chunks::<2>().0.iter().map(|[x, y]| (kappen(*x, BREITE), kappen(*y, HOEHE))).collect();
                weg += q.windows(2).map(|w| strecke(w[0], w[1])).sum::<u32>();
            }
        }
        if weg > WEG_JE_NACHRICHT || schritte.iter().any(zu_viel) {
            return Err(PortError::new(400, "invalid", say!(de: "Diese Angaben passen nicht.", en: "These details don’t work.")));
        }
        self.nr = nr;
        for s in schritte {
            self.schritt(s, now);
        }
        if !schritte.is_empty() {
            self.bewegt = now;
            (self.ungesichert, self.gemalt) = (true, true);
        }
        Ok(())
    }

    fn schritt(&mut self, s: &Schritt, now: Duration) {
        match s {
            Schritt::Strich { neu, f, d, p, e } => {
                let q = p.as_chunks::<2>().0.iter().map(|[x, y]| (kappen(*x, BREITE), kappen(*y, HOEHE)));
                let mut letzter = match self.getan.back() {
                    Some(Getan::Strich { p, .. }) if !neu && self.stift => p.last().copied(),
                    _ => None,
                };
                if letzter.is_none() && p.len() < 2 {
                    return;
                }
                if letzter.is_none() {
                    self.dazu(Getan::Strich { f: *f, d: *d, p: Vec::new(), weg: 0 });
                }
                for b in q {
                    let a = letzter.unwrap_or(b);
                    let k = linie(&mut self.px, a, b, *d, *f);
                    self.weiter(k, now);
                    if let Some(Getan::Strich { p, weg, .. }) = self.getan.back_mut() {
                        *weg += strecke(a, b);
                        p.push(b);
                        if *weg > WEG || p.len() > PUNKTE {
                            self.dazu(Getan::Strich { f: *f, d: *d, p: vec![b], weg: 0 });
                        }
                    }
                    letzter = Some(b);
                }
                self.stift = !e;
            }
            Schritt::Leeren => {
                self.stift = false;
                self.dazu(Getan::Leeren);
                self.px.fill(1);
                self.weiter(Some(ALLES), now);
            }
            Schritt::Zurueck => {
                self.stift = false;
                if self.getan.pop_back().is_some() {
                    let alt = std::mem::replace(&mut self.px, self.grund.clone());
                    for g in &self.getan {
                        g.malen(&mut self.px);
                    }
                    let k = unterschied(&alt, &self.px);
                    self.weiter(k, now);
                }
            }
        }
    }

    fn dazu(&mut self, g: Getan) {
        self.getan.push_back(g);
        if self.getan.len() > ZURUECK {
            if let Some(alt) = self.getan.pop_front() {
                alt.malen(&mut self.grund);
            }
        }
    }

    /// Bild für die Oberfläche. Danach lässt sich nichts Früheres zurücknehmen,
    /// denn die Oberfläche kennt die Striche nicht mehr.
    pub fn laden(&mut self) -> Vec<u8> {
        self.stift = false;
        self.getan.clear();
        self.grund.clone_from(&self.px);
        self.logisch().to_png(Look::Panel)
    }

    /// Als Foto. In Farbe kräftiger als am Display: Die Aufbereitung von Fotos
    /// macht aus dem dunklen Grün des Displays sonst Schwarz.
    pub fn png(&self) -> Vec<u8> {
        if self.mode != PanelMode::Color6 {
            return self.logisch().to_png(Look::Nominal);
        }
        let mut aus = Vec::new();
        let mut e = png::Encoder::new(&mut aus, BREITE as u32, HOEHE as u32);
        e.set_color(png::ColorType::Indexed);
        e.set_depth(png::BitDepth::Eight);
        e.set_palette(&FOTOFARBEN[..]);
        let fertig = e.write_header().and_then(|mut w| w.write_image_data(&self.px));
        debug_assert!(fertig.is_ok());
        aus
    }

    fn logisch(&self) -> Frame {
        Frame { width: BREITE as u32, height: HOEHE as u32, mode: self.mode, pixels: self.px.clone() }
    }

    /// Wie es ans Display geht.
    pub fn frame(&self) -> Frame {
        let mut f = self.logisch();
        if self.gedreht {
            f.pixels.reverse();
        }
        f
    }

    fn pause(&self, heute: u32) -> bool {
        self.teile >= JE_SITZUNG || heute >= JE_TAG
    }

    fn unten(&self, now: Duration) -> bool {
        self.stift && now.saturating_sub(self.bewegt) < STIFT
    }

    /// Mitten im Strich hört das Display nie auf.
    pub fn live(&self, heute: u32, now: Duration) -> bool {
        self.kann_live && (!self.pause(heute) || self.unten(now) && self.teile > 0)
    }

    fn auffrischen(&self, now: Duration) -> bool {
        let Some(voll) = self.voll else { return true };
        let (n, her) = (self.seit_voll, now.saturating_sub(voll));
        let ruht = now.saturating_sub(self.bewegt);
        n >= FRISCH_IMMER
            || !self.unten(now) && n > 0 && (n >= FRISCH_SPAET.0 || her >= FRISCH_SPAET.1)
            || n >= FRISCH_AB && her >= FRISCH_ABSTAND && ruht >= FRISCH_PAUSE
    }

    /// Ist jetzt ein ganzes Bild dran?
    pub fn braucht_voll(&self, heute: u32, now: Duration) -> bool {
        self.zeigen || self.live(heute, now) && self.auffrischen(now)
    }

    /// Das ganze Bild ist unterwegs: Was jetzt offen ist, steckt darin.
    pub fn voll_los(&mut self) {
        (self.zeigen, self.zeichnet, self.offen) = (false, true, None);
    }

    pub fn voll_fertig(&mut self, ok: bool, now: Duration) {
        self.zeichnet = false;
        if ok {
            (self.seit_voll, self.voll) = (0, Some(now));
        } else {
            (self.offen, self.voll) = (Some(ALLES), None);
        }
    }

    /// Lohnt es, das Display für Teilbilder bereitzuhalten?
    pub fn bereit(&self, heute: u32, now: Duration) -> bool {
        self.ende.is_none() && self.live(heute, now) && !self.braucht_voll(heute, now)
            && (self.offen.is_some() || now.saturating_sub(self.bewegt) < BEREIT)
    }

    /// Von selbst zu Ende?
    pub fn vorbei(&self, now: Duration) -> bool {
        now.saturating_sub(self.bewegt) >= RUHE || now.saturating_sub(self.gehoert) >= WEG_WAR
    }

    fn tick(&mut self, now: Duration) -> Option<Tick> {
        let k = self.offen.take()?;
        let (x0, x1) = (k.x0 & !7, (k.x1 + 7) & !7);
        let k = Flaeche { x0, x1, ..k };
        self.fenster = Some(k);
        self.warte = now.saturating_sub(self.offen_seit);
        let mut black = Vec::with_capacity(((x1 - x0) / 8 * (k.y1 - k.y0)) as usize);
        let bit = |x: i32, y: i32| u8::from(self.px[(y * BREITE + x) as usize] == 0);
        let (window, y_von) = if self.gedreht {
            ((BREITE - x1, HOEHE - k.y1, BREITE - x0, HOEHE - k.y0), HOEHE - k.y1)
        } else {
            ((x0, k.y0, x1, k.y1), k.y0)
        };
        for y in y_von..y_von + k.y1 - k.y0 {
            for x in (window.0..window.2).step_by(8) {
                black.push((x..x + 8).fold(0, |b, x| {
                    b << 1 | if self.gedreht { bit(BREITE - 1 - x, HOEHE - 1 - y) } else { bit(x, y) }
                }));
            }
        }
        let u = |v: i32| v as usize;
        Some(Tick { window: Window { x0: u(window.0), y0: u(window.1), x1: u(window.2), y1: u(window.3) }, black })
    }
}

fn unterschied(a: &[u8], b: &[u8]) -> Option<Flaeche> {
    let breite = BREITE as usize;
    let mut k = None;
    for (y, (a, b)) in (0..).zip(a.chunks_exact(breite).zip(b.chunks_exact(breite))) {
        let von = a.iter().zip(b).position(|(a, b)| a != b);
        let bis = a.iter().zip(b).rposition(|(a, b)| a != b);
        if let (Some(von), Some(bis)) = (von, bis) {
            k = dazu(k, Some(Flaeche { x0: von as i32, y0: y, x1: bis as i32 + 1, y1: y + 1 }));
        }
    }
    k
}

#[derive(Default, Serialize, Deserialize)]
struct Zaehler {
    tag: String,
    teile: u32,
}

#[derive(Default)]
pub struct Innen {
    pub sitzung: Option<Sitzung>,
    heute: Zaehler,
    /// So viele stehen auf der Karte.
    gezaehlt: u32,
    /// Teilbilder, die die Engine noch nicht gezählt hat.
    pub ungezaehlt: u32,
    pub letztes: Option<String>,
}

/// Die eine Malfläche des Rahmens.
#[derive(Default)]
pub struct Brett(Mutex<Innen>);

impl Brett {
    pub fn innen(&self) -> MutexGuard<'_, Innen> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Entwurf auf der Karte: übersteht Neustart und Stromausfall.
pub fn entwurf(dir: &std::path::Path) -> PathBuf {
    dir.join("cache").join("malen.png")
}

fn zaehler(dir: &std::path::Path) -> PathBuf {
    dir.join("cache").join("malen.json")
}

pub fn fremd() -> PortError {
    PortError::new(409, "malen_vorbei", say!(de: "Das Malen ist zu Ende. Dein Bild liegt unter Fotos im Album „Gemalt“.", en: "Painting has ended. Your picture is under Photos in the album “Painted”."))
}

impl Innen {
    pub fn heute(&self) -> u32 {
        self.heute.teile
    }

    pub fn tag(&mut self, tag: &str, dir: &std::path::Path) {
        if self.heute.tag.is_empty() {
            self.heute = std::fs::read(zaehler(dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            self.gezaehlt = self.heute.teile;
        }
        if self.heute.tag != tag {
            self.heute = Zaehler { tag: tag.into(), teile: 0 };
        }
    }

    /// Entwurf und Tageszähler auf die Karte.
    pub fn sichern(&mut self, dir: &std::path::Path) -> std::io::Result<()> {
        if self.heute.tag.is_empty() {
            // Noch nie gelesen: Der Zähler auf der Karte gilt.
            return Ok(());
        }
        std::fs::create_dir_all(dir.join("cache"))?;
        if self.heute.teile != self.gezaehlt {
            std::fs::write(zaehler(dir), serde_json::to_vec(&self.heute)?)?;
            self.gezaehlt = self.heute.teile;
        }
        if let Some(s) = self.sitzung.as_mut().filter(|s| s.ungesichert) {
            let ziel = entwurf(dir);
            let neu = ziel.with_extension("neu");
            std::fs::write(&neu, s.png())?;
            std::fs::rename(neu, ziel)?;
            s.ungesichert = false;
        }
        Ok(())
    }

    /// Eigene, laufende Sitzung.
    pub fn meine(&mut self, id: &str) -> Result<&mut Sitzung, PortError> {
        self.sitzung.as_mut().filter(|s| s.id == id && s.ende.is_none()).ok_or_else(fremd)
    }

    pub fn stand(&self, meine: Option<&str>, mode: PanelMode, now: Duration) -> Malstand {
        let s = self.sitzung.as_ref().filter(|s| s.ende.is_none());
        let heute = self.heute.teile;
        Malstand {
            aktiv: s.is_some(),
            breite: BREITE,
            hoehe: HOEHE,
            mode: s.map_or(mode, |s| s.mode),
            live: s.is_some_and(|s| s.live(heute, now)),
            pause: s.is_some_and(|s| s.kann_live && s.pause(heute)),
            // Bis zur ersten leeren Fläche kann es nach einem frischen Bild eine halbe Minute dauern.
            zeichnet: s.is_some_and(|s| s.zeichnet || s.live(heute, now) && s.voll.is_none()),
            offen: s.is_some_and(|s| s.live(heute, now) && (s.offen.is_some() || s.fenster.is_some()) || s.zeigen),
            nr: s.map_or(0, |s| s.nr),
            teile: s.map_or(0, |s| s.teile),
            heute,
            warte_ms: s.map_or(0, |s| s.warte.as_millis() as u32),
            sitzung: s.filter(|s| Some(s.id.as_str()) == meine).map(|s| s.id.clone()),
            bild: None,
            foto: self.letztes.clone(),
        }
    }

    pub fn gehoert(&mut self, id: &str, now: Duration) {
        if let Some(s) = self.sitzung.as_mut().filter(|s| s.id == id) {
            s.gehoert = now;
        }
    }

    pub fn zeigen(&mut self, id: &str, now: Duration) -> Result<(), PortError> {
        let s = self.meine(id)?;
        (s.zeigen, s.gehoert, s.bewegt) = (true, now, now);
        Ok(())
    }
}

/// Zeit und Kanal während des Laufs.
pub trait Takt {
    fn mono(&self) -> Duration;
    /// Wartet, kürzer wenn es Neues gibt. `false`: aufhören.
    fn rast(&mut self, d: Duration) -> bool;
    /// Einmal je Minute.
    fn lebt(&mut self);
}

/// Lauf am Display, bis eine Pause, ein ganzes Bild oder das Ende kommt.
pub struct Gang<T> {
    pub brett: Arc<Brett>,
    pub takt: T,
    gemeldet: Duration,
}

impl<T: Takt> Gang<T> {
    pub fn new(brett: Arc<Brett>, takt: T) -> Self {
        let gemeldet = takt.mono();
        Gang { brett, takt, gemeldet }
    }
}

impl<T: Takt> Ticker for Gang<T> {
    fn next(&mut self) -> Option<Tick> {
        loop {
            let now = self.takt.mono();
            if now.saturating_sub(self.gemeldet) >= Duration::from_secs(60) {
                self.gemeldet = now;
                self.takt.lebt();
            }
            if !self.takt.rast(Duration::ZERO) {
                return None;
            }
            {
                let mut innen = self.brett.innen();
                let heute = innen.heute.teile;
                let s = innen.sitzung.as_mut()?;
                if !s.bereit(heute, now) {
                    return None;
                }
                if let Some(t) = s.tick(now) {
                    return Some(t);
                }
            }
            // Kurz genug, um eine fällige Auffrischung nicht zu verschlafen.
            if !self.takt.rast(Duration::from_secs(1)) {
                return None;
            }
        }
    }

    fn wait(&mut self, _: Phase) -> bool {
        true
    }

    fn shown(&mut self, _: &Tick) {
        let mut innen = self.brett.innen();
        innen.heute.teile += 1;
        innen.ungezaehlt += 1;
        if let Some(s) = &mut innen.sitzung {
            s.teile += 1;
            s.seit_voll += 1;
            s.fenster = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    fn strich(neu: bool, p: &[i16], e: bool) -> Schritt {
        Schritt::Strich { neu, f: 0, d: 8, p: p.to_vec(), e }
    }

    fn sitzung(gedreht: bool) -> Sitzung {
        let mut s = Sitzung::neu("a".into(), Frame::filled(800, 480, PanelMode::Mono, 1), true, gedreht, Duration::ZERO);
        s.voll_los();
        s.voll_fertig(true, Duration::ZERO);
        s
    }

    fn schwarz(s: &Sitzung) -> usize {
        s.px.iter().filter(|p| **p == 0).count()
    }

    struct Hand {
        jetzt: Duration,
        /// Was während der Durchgänge ankommt.
        kommt: VecDeque<(Duration, u32, Vec<Schritt>)>,
        brett: Arc<Brett>,
    }

    impl Hand {
        fn bis(&mut self, t: Duration) {
            while self.kommt.front().is_some_and(|k| k.0 <= t) {
                let (at, nr, s) = self.kommt.pop_front().unwrap();
                self.brett.innen().sitzung.as_mut().unwrap().schritte(nr, &s, at).unwrap();
            }
            self.jetzt = t;
        }
    }

    impl Takt for Hand {
        fn mono(&self) -> Duration {
            self.jetzt
        }
        fn rast(&mut self, d: Duration) -> bool {
            self.bis(self.jetzt + d);
            true
        }
        fn lebt(&mut self) {}
    }

    #[test]
    fn points_during_a_pass_become_one_window() {
        let brett = Arc::new(Brett::default());
        brett.innen().sitzung = Some(sitzung(false));
        // 40 Nachrichten in 4 s, ein Durchgang dauert 600 ms.
        let kommt = (0..40).map(|i| (MS * 100 * i, i + 1, vec![strich(i == 0, &[100 + i as i16 * 10, 100], i == 39)])).collect();
        let mut g = Gang::new(brett.clone(), Hand { jetzt: Duration::ZERO, kommt, brett: brett.clone() });
        let mut n = 0;
        while let Some(t) = g.next() {
            assert!(t.window.x0 % 8 == 0 && t.window.x1 % 8 == 0 && t.black.len() == (t.window.x1 - t.window.x0) / 8 * (t.window.y1 - t.window.y0));
            let ende = g.takt.jetzt + MS * 600;
            g.takt.bis(ende);
            g.shown(&t);
            n += 1;
        }
        assert!((6..=9).contains(&n), "{n}");
        // Aufgehört hat es von selbst, eine halbe Minute nach dem letzten Strich.
        assert!(g.takt.jetzt >= Duration::from_secs(30) && g.takt.jetzt < Duration::from_secs(40));
        let innen = brett.innen();
        let s = innen.sitzung.as_ref().unwrap();
        assert!(s.offen.is_none() && s.teile == n && innen.ungezaehlt == n);
    }

    #[test]
    fn windows_show_exactly_the_canvas_also_upside_down() {
        for gedreht in [false, true] {
            let mut s = sitzung(gedreht);
            s.schritte(1, &[strich(true, &[13, 7, 201, 90, 795, 479], true)], MS).unwrap();
            let t = s.tick(MS).unwrap();
            let mut da = Frame::filled(800, 480, PanelMode::Mono, 1);
            let bits = t.black.iter().flat_map(|b| (0..8).rev().map(move |i| b >> i & 1));
            let orte = (t.window.y0..t.window.y1).flat_map(|y| (t.window.x0..t.window.x1).map(move |x| y * 800 + x));
            for (at, b) in orte.zip(bits) {
                da.pixels[at] = 1 - b;
            }
            assert_eq!(da, s.frame());
        }
    }

    #[test]
    fn repeated_and_missing_messages() {
        let mut s = sitzung(false);
        s.schritte(1, &[strich(true, &[10, 10], false)], MS).unwrap();
        s.schritte(1, &[Schritt::Leeren], MS).unwrap();
        assert!(schwarz(&s) > 0);
        assert_eq!(s.schritte(3, &[Schritt::Leeren], MS).unwrap_err().code, "malen_luecke");
        // Ein Strich über zwei Nachrichten bleibt einer.
        s.schritte(2, &[strich(false, &[100, 10], true)], MS).unwrap();
        assert_eq!((s.px[10 * 800 + 55], s.getan.len()), (0, 1));
    }

    #[test]
    fn undo_also_takes_back_clearing() {
        let mut s = sitzung(false);
        s.schritte(1, &[strich(true, &[10, 10, 90, 90], true)], MS).unwrap();
        let vorher = s.px.clone();
        s.schritte(2, &[Schritt::Leeren], MS).unwrap();
        assert_eq!(schwarz(&s), 0);
        s.schritte(3, &[Schritt::Zurueck], MS).unwrap();
        assert_eq!(s.px, vorher);
        s.schritte(4, &[Schritt::Zurueck, Schritt::Zurueck, Schritt::Zurueck], MS).unwrap();
        assert_eq!(schwarz(&s), 0);
        // Nur die letzten 50 Schritte, ältere bleiben stehen.
        let viele: Vec<_> = (0..60).map(|i| strich(true, &[i * 12 + 10, 200], true)).collect();
        s.schritte(5, &viele, MS).unwrap();
        s.schritte(6, &vec![Schritt::Zurueck; 60], MS).unwrap();
        assert!(schwarz(&s) > 0 && s.getan.is_empty());
    }

    #[test]
    fn nonsense_neither_breaks_nor_grows() {
        let mut s = sitzung(false);
        s.schritte(1, &[strich(true, &[i16::MIN, i16::MAX, i16::MAX, i16::MIN], true), strich(false, &[], true), strich(false, &[5], false)], MS).unwrap();
        let wild: Vec<i16> = (0..2000).map(|i| if i % 4 < 2 { i16::MIN } else { i16::MAX }).collect();
        assert_eq!(s.schritte(2, &vec![strich(true, &wild, false); 64], MS).unwrap_err().status, 400);
        let farbe = Schritt::Strich { neu: true, f: 3, d: 8, p: vec![1, 1], e: true };
        assert_eq!(s.schritte(2, &[farbe], MS).unwrap_err().status, 400);
        for nr in 2..400 {
            let hin = if nr % 2 == 0 { [0, 0, 790, 470] } else { [790, 470, 0, 0] };
            s.schritte(nr, &vec![strich(false, &hin, false); 20], MS).unwrap();
        }
        assert!(s.getan.len() <= ZURUECK);
        assert!(s.getan.iter().all(|g| !matches!(g, Getan::Strich { p, .. } if p.len() > PUNKTE + 1)));
    }

    #[test]
    fn whole_pictures_wait_for_the_pen() {
        let sek = Duration::from_secs;
        let mut s = sitzung(false);
        s.schritte(1, &[strich(true, &[1, 1], false)], sek(599)).unwrap();
        s.seit_voll = 700;
        assert!(!s.braucht_voll(0, sek(600)));
        s.schritte(2, &[strich(false, &[9, 9], true)], sek(600)).unwrap();
        assert!(s.braucht_voll(0, sek(600)));
        // Pause: erst nach 180 s seit dem letzten ganzen Bild und ab 5 Teilbildern.
        s.voll_los();
        s.voll_fertig(true, sek(600));
        s.seit_voll = 5;
        assert!(!s.braucht_voll(0, sek(779)) && s.braucht_voll(0, sek(780)));
        s.seit_voll = 4;
        assert!(!s.braucht_voll(0, sek(780)));
    }

    #[test]
    fn the_limit_never_cuts_a_line() {
        let mut s = sitzung(false);
        s.schritte(1, &[strich(true, &[1, 1], false)], MS).unwrap();
        s.teile = JE_SITZUNG;
        assert!(s.live(0, MS * 2));
        s.schritte(2, &[strich(false, &[9, 9], true)], MS * 3).unwrap();
        assert!(!s.live(0, MS * 4) && !s.bereit(0, MS * 4));
        s.zeigen = true;
        assert!(s.braucht_voll(0, MS * 4));
        s.teile = 0;
        assert!(s.live(JE_TAG - 1, MS * 4) && !s.live(JE_TAG, MS * 4));
    }

    #[test]
    fn a_session_ends_on_its_own() {
        let mut s = sitzung(false);
        s.schritte(1, &[strich(true, &[1, 1], true)], MS).unwrap();
        assert!(!s.vorbei(WEG_WAR) && s.vorbei(WEG_WAR + MS));
        s.gehoert = RUHE;
        assert!(!s.vorbei(RUHE) && s.vorbei(RUHE + MS));
    }
}
