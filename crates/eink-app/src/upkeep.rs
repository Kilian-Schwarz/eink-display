//! Pflege im Hintergrund: Platz im Blick behalten und, nur auf Wunsch, die
//! vorhandenen Fotos sparsamer packen.
//!
//! Ein Foto wird nur ersetzt, wenn das Panelbild praktisch gleich bleibt. Der
//! Lauf geht Foto für Foto, macht dazwischen Pausen und setzt nach einem
//! Neustart dort fort, wo er war (`cache/optimize.json`).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eink_core::intake::{intake, is_turned, Intake};
use eink_core::ports::{OptimizeItem, OptimizeResult, OptimizeState, UpkeepPort};
use eink_core::{decode_image, AdjustProps, Decoded, PhotoFit, Store};
use eink_image::{prepare_gray, prepare_rgb, quantize_gray, quantize_rgb, Adjust, Dither, GrayImage, Panel, RgbImage, RgbView};

use crate::energy::Meter;
use crate::engine::lock;

const TEND_EVERY: Duration = Duration::from_secs(6 * 3600);
/// Darunter lohnt der Tausch nicht: Er kostet selbst einen Schreibvorgang.
const WORTH: f64 = 0.85;
const MIN_GAIN: u64 = 20 << 10;

// --- Vergleich ---

/// Größter erlaubter Abstand der Panelbilder, gemessen am unvermeidlichen
/// Rauschen, siehe [`same_on_panel`].
const NOISE: f64 = 1.25;
/// Mittlere Helligkeitsverschiebung vor dem Rastern, in Stufen von 255.
const TONE: f64 = 1.5;
/// Kantenlänge der Felder, über die sie gemittelt wird. Das Korn einzelner
/// Pixel, das beim Packen ein anderes wird, hebt sich darin auf.
const FIELD: usize = 16;

/// Ein Foto, wie es eine Displayart zeigt.
struct View {
    /// Helligkeit je Feld im aufbereiteten Bild vor dem Rastern, sRGB.
    tone: Vec<f32>,
    /// Was das Auge aus einem halben Meter sieht: Panelbild, geglättet, linear.
    seen: Vec<f32>,
    /// Abstand zum selben Bild, eine Stufe heller gerastert.
    noise: f64,
}

/// Ein Foto in S/W, 4 Graustufen und Farbe.
pub struct Shots {
    graphic: bool,
    views: Vec<View>,
}

/// Fotos füllen das ganze Display, so wie es der Rahmen auch tut.
fn view(image: &Decoded, mode: &Panel, adjust: &Adjust, fit: PhotoFit) -> Option<View> {
    let (dw, dh) = (800usize, 480usize);
    let (w, h) = (image.width as usize, image.height as usize);
    let rect = if fit == PhotoFit::Contain {
        [0, 0, w, h]
    } else if w * dh > h * dw {
        let cw = (h * dw / dh).max(1);
        [(w - cw) / 2, 0, cw, h]
    } else {
        let ch = (w * dh / dw).max(1);
        [0, (h - ch) / 2, w, ch]
    };
    let (tw, th) = if fit == PhotoFit::Contain {
        let scale = (dw as f64 / w as f64).min(dh as f64 / h as f64);
        (((w as f64 * scale) as usize).max(1), ((h as f64 * scale) as usize).max(1))
    } else {
        (dw, dh)
    };
    let src = RgbView::new(&image.rgb, w, rect).ok()?;
    let mask = vec![1; tw * th];
    let brighter = |px: &[u8]| px.iter().map(|v| v.saturating_add(1)).collect();
    let (tone, seen, near) = if mode.is_gray() {
        let mut g = prepare_gray(src, tw, th, adjust, mode).ok()?;
        let seen = |g: &GrayImage| {
            let q = quantize_gray(g, &mask, mode, Dither::default()).ok()?;
            Some(blur(&q.preview_gray(mode), tw, th, 1))
        };
        let one = seen(&g)?;
        let tone = fields(&g.data, tw, 1);
        g.data = brighter(&g.data);
        (tone, one, seen(&g)?)
    } else {
        let mut c = prepare_rgb(src, tw, th, adjust, mode).ok()?;
        let seen = |c: &RgbImage| {
            let q = quantize_rgb(c, &mask, mode, Dither::default()).ok()?;
            Some(blur(&q.preview_rgb(mode), tw, th, 3))
        };
        let one = seen(&c)?;
        let tone = fields(&c.data, tw, 3);
        c.data = brighter(&c.data);
        (tone, one, seen(&c)?)
    };
    let noise = distance(&seen, &near);
    Some(View { tone, seen, noise })
}

/// Mittelwerte je Feld und Farbe.
fn fields(px: &[u8], w: usize, n: usize) -> Vec<f32> {
    let mut out = Vec::new();
    for band in px.chunks(w * n * FIELD) {
        for x in (0..w).step_by(FIELD) {
            let to = (x + FIELD).min(w);
            for c in 0..n {
                let row = |r: &[u8]| r[x * n..to * n].iter().skip(c).step_by(n).map(|&v| u32::from(v)).sum::<u32>();
                let sum: u32 = band.chunks(w * n).map(row).sum();
                out.push(sum as f32 / ((to - x) * band.len() / (w * n)) as f32);
            }
        }
    }
    out
}

/// Glättet mit 1-4-6-4-1 in beide Richtungen, in linearem Licht.
fn blur(px: &[u8], w: usize, h: usize, n: usize) -> Vec<f32> {
    const K: [f32; 5] = [0.0625, 0.25, 0.375, 0.25, 0.0625];
    let light: Vec<f32> = px.iter().map(|&v| (f32::from(v) / 255.0).powf(2.2)).collect();
    let pass = |src: &[f32], across: bool| {
        let mut out = vec![0.0; src.len()];
        for y in 0..h {
            for x in 0..w {
                for (i, k) in K.iter().enumerate() {
                    let (sx, sy) = if across {
                        ((x + i).saturating_sub(2).min(w - 1), y)
                    } else {
                        (x, (y + i).saturating_sub(2).min(h - 1))
                    };
                    for c in 0..n {
                        out[(y * w + x) * n + c] += k * src[(sy * w + sx) * n + c];
                    }
                }
            }
        }
        out
    };
    pass(&pass(&light, true), false)
}

fn distance(a: &[f32], b: &[f32]) -> f64 {
    let sum: f64 = a.iter().zip(b).map(|(a, b)| f64::from(a - b).powi(2)).sum();
    (sum / a.len().max(1) as f64).sqrt()
}

pub fn shots(image: &Decoded, adjust: &Adjust, fit: PhotoFit) -> Option<Shots> {
    let views = [Panel::mono(), Panel::gray4(), Panel::spectra6()]
        .iter()
        .map(|panel| view(image, panel, adjust, fit))
        .collect::<Option<_>>()?;
    Some(Shots { graphic: image.graphic, views })
}

/// Ob zwei Fassungen eines Fotos am Panel praktisch gleich aussehen.
///
/// Punkt für Punkt lässt sich das nicht vergleichen: Beim Rastern verschiebt
/// schon ein um eine einzige Stufe helleres Pixel alle folgenden Punkte. Als
/// Maßstab dient deshalb genau diese Verschiebung: das Original, einmal um 1
/// von 255 heller gerastert, was niemand sieht. Die neue Fassung darf nur wenig
/// weiter weg sein. Dazu müssen Flächen vor dem Rastern im Mittel auf 1,5 Stufen
/// übereinstimmen, damit keine gleichmäßige Verschiebung untergeht.
pub fn same_on_panel(old: &Shots, new: &Shots) -> bool {
    // Zeichnungen rastert der Rahmen anders als Fotos.
    old.graphic == new.graphic
        && old.views.iter().zip(&new.views).all(|(a, b)| {
            let tone: f64 = a.tone.iter().zip(&b.tone).map(|(a, b)| f64::from((a - b).abs())).sum();
            a.tone.len() == b.tone.len()
                && tone / a.tone.len() as f64 <= TONE
                && distance(&a.seen, &b.seen) <= a.noise * NOISE + 1e-4
        })
}

// --- Lauf ---

/// Prüft ein Foto. `Some` nur, wenn sich der Tausch lohnt und nichts ändert.
fn try_photo(store: &Store, name: &str) -> (OptimizeItem, Option<(Vec<u8>, Intake)>) {
    let mut item = OptimizeItem { name: name.into(), before: 0, after: 0, result: OptimizeResult::Kept };
    let Ok(bytes) = store.image_path(name).and_then(|p| Ok(std::fs::read(p)?)) else {
        item.result = OptimizeResult::Failed;
        return (item, None);
    };
    item.before = bytes.len() as u64;
    item.after = item.before;
    if is_turned(&bytes) {
        return (item, None);
    }
    let Ok(new) = intake(bytes.clone()) else {
        item.result = OptimizeResult::Failed;
        return (item, None);
    };
    let after = new.bytes.len() as u64;
    if after + MIN_GAIN > item.before || after as f64 > item.before as f64 * WORTH {
        return (item, None);
    }
    let extra = store.photos().photos.remove(name).unwrap_or_default();
    let a: AdjustProps = extra.adjust.unwrap_or_default();
    let adjust = Adjust {
        auto: a.auto,
        brightness: a.brightness,
        contrast: a.contrast,
        sharpness: a.sharpness,
        lift: a.lift,
    };
    // Nacheinander, nie beide entpackt im Speicher.
    let shot = |b: &[u8]| shots(&decode_image(b).ok()?, &adjust, extra.fit);
    let same = matches!((shot(&bytes), shot(&new.bytes)), (Some(o), Some(n)) if same_on_panel(&o, &n));
    if !same {
        item.result = OptimizeResult::Differs;
        return (item, None);
    }
    item.after = after;
    item.result = OptimizeResult::Smaller;
    (item, Some((bytes, new)))
}

fn state_path(data: &Path) -> PathBuf {
    data.join("cache/optimize.json")
}

fn save(data: &Path, s: &OptimizeState) {
    // Nur ein Merkzettel: Fehlt er, beginnt der Lauf von vorn.
    let path = state_path(data);
    let tmp = path.with_extension("tmp");
    let r = serde_json::to_vec(s)
        .map_err(std::io::Error::other)
        .and_then(|b| std::fs::write(&tmp, b))
        .and_then(|()| std::fs::rename(&tmp, &path));
    if let Err(e) = r {
        log::warn!("Stand der Fotopflege nicht gespeichert: {e}");
    }
}

/// Ein ganzer Lauf. `each` bekommt den Stand nach jedem Foto und sagt, ob es
/// weitergeht.
pub fn run(store: &Store, mut state: OptimizeState, mut each: impl FnMut(&OptimizeState) -> bool) -> OptimizeState {
    let names: Vec<String> = store.images().into_iter().map(|m| m.filename).collect();
    state.total = names.len();
    state.running = true;
    for name in names {
        if state.items.iter().any(|i| i.name == name) {
            continue;
        }
        let (mut item, found) = try_photo(store, &name);
        if let Some((old, new)) = found.filter(|_| state.apply) {
            if let Err(e) = store.swap_image(&name, &old, &new) {
                log::warn!("Foto nicht ersetzt: {e}");
                item.after = item.before;
                item.result = OptimizeResult::Failed;
            }
        }
        state.items.push(item);
        if !each(&state) {
            state.running = false;
            return state;
        }
    }
    state.running = false;
    state.done = true;
    if state.apply {
        store.note("optimized", "");
    }
    state
}

enum Order {
    Start(bool),
    /// Die Steckdose in Home Assistant ablesen.
    Plug,
}

pub struct Upkeep {
    state: Arc<Mutex<OptimizeState>>,
    stop: Arc<Mutex<bool>>,
    tx: Mutex<Sender<Order>>,
    meter: Arc<Meter>,
}

impl UpkeepPort for Upkeep {
    fn optimize_state(&self) -> OptimizeState {
        lock(&self.state).clone()
    }

    fn optimize(&self, apply: bool) -> bool {
        let mut s = lock(&self.state);
        if s.running {
            return false;
        }
        *lock(&self.stop) = false;
        *s = OptimizeState { apply, running: true, ..OptimizeState::default() };
        lock(&self.tx).send(Order::Start(apply)).is_ok()
    }

    fn optimize_stop(&self) {
        *lock(&self.stop) = true;
    }

    fn energy(&self) -> Option<eink_core::energy::Report> {
        Some(self.meter.report())
    }

    fn energy_stop(&self) {
        self.meter.read();
    }

    fn energy_changed(&self) {
        let _ = lock(&self.tx).send(Order::Plug);
    }
}

impl Upkeep {
    /// Der Faden dazu ist [`Worker::run`]. `changed` läuft nach jedem Tausch.
    pub fn new(store: Store, clock: Arc<dyn eink_core::Clock>, own: crate::own::Own, changed: Box<dyn Fn() + Send>) -> (Upkeep, Worker) {
        let (tx, rx) = std::sync::mpsc::channel();
        let state = std::fs::read(state_path(store.dir()))
            .ok()
            .and_then(|b| serde_json::from_slice::<OptimizeState>(&b).ok())
            .unwrap_or_default();
        // Abgebrochen durch Neustart: weiter, aber nur was gewünscht war.
        if state.running {
            let _ = tx.send(Order::Start(state.apply));
        }
        let (state, stop) = (Arc::new(Mutex::new(state)), Arc::new(Mutex::new(false)));
        let meter = Arc::new(Meter::new(store.clone(), clock, own));
        let worker = Worker { meter: meter.clone(), store, rx, state: state.clone(), stop: stop.clone(), changed };
        (Upkeep { state, stop, tx: Mutex::new(tx), meter }, worker)
    }
}

pub struct Worker {
    store: Store,
    rx: Receiver<Order>,
    state: Arc<Mutex<OptimizeState>>,
    stop: Arc<Mutex<bool>>,
    meter: Arc<Meter>,
    changed: Box<dyn Fn() + Send>,
}

impl Worker {
    pub fn run(self) {
        lowest_priority();
        loop {
            match self.store.tend_storage() {
                Ok(level) if level >= eink_core::StorageLevel::Tight => {
                    log::warn!("Auf der Speicherkarte wird der Platz knapp");
                }
                Err(e) => log::warn!("Speicherplatz: {e}"),
                _ => {}
            }
            // Kein eigener Takt: Die Zähler des Kernels laufen von selbst weiter.
            self.meter.read_plug();
            match self.rx.recv_timeout(TEND_EVERY) {
                Ok(Order::Start(apply)) => self.optimize(apply),
                Ok(Order::Plug) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn optimize(&self, apply: bool) {
        let begin = OptimizeState { apply, ..lock(&self.state).clone() };
        save(self.store.dir(), &OptimizeState { running: true, ..begin.clone() });
        let mut last = Instant::now();
        let end = run(&self.store, begin, |s| {
            *lock(&self.state) = s.clone();
            save(self.store.dir(), s);
            if s.apply && s.items.last().is_some_and(|i| i.result == OptimizeResult::Smaller) {
                (self.changed)();
            }
            // So lange ruhen wie rechnen: Die Oberfläche bleibt flüssig.
            std::thread::sleep(last.elapsed().min(Duration::from_secs(30)));
            last = Instant::now();
            !*lock(&self.stop)
        });
        save(self.store.dir(), &end);
        *lock(&self.state) = end;
    }
}

/// Nur rechnen, wenn sonst niemand will.
fn lowest_priority() {
    #[cfg(target_os = "linux")]
    // SAFETY: setpriority ändert nur diesen Faden (0 = der aufrufende).
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 19);
    }
}

#[cfg(test)]
mod tests;
