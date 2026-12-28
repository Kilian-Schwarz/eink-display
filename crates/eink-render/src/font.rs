//! Schriften, Ausrichtung am Pixelraster und Zeichenabstände.
//!
//! Gezeichnet wird immer mit den Rasterhinweisen für 1 Bit: Senkrechte und
//! waagerechte Striche bekommen ganze Pixelbreiten, die Laufweite ist
//! ganzzahlig. Ein Zeichen sieht dadurch an jeder Stelle gleich aus. In vier
//! Graustufen kommen nur an den Rundungen Zwischentöne dazu.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::time::Duration;

use eink_core::{say, MediaView, Say};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{
    DrawSettings, Engine, HintingInstance, HintingOptions, OutlineGlyphCollection, OutlinePen,
    Target,
};
use skrifa::{GlyphId, MetadataProvider};
use swash::shape::ShapeContext;
use tiny_skia::{Path, PathBuilder, Transform};

use crate::raster::{fill, Bitmap};

macro_rules! embedded {
    ($name:literal) => {
        Data::Static(include_bytes!(concat!("../fonts/", $name, ".ttf")))
    };
}

#[derive(Clone)]
enum Data {
    Static(&'static [u8]),
    Shared(Arc<Vec<u8>>),
}

impl Data {
    fn bytes(&self) -> &[u8] {
        match self {
            Data::Static(b) => b,
            Data::Shared(b) => b,
        }
    }
}

/// Neigung für kursiv ohne eigene Schrift, etwa 12 Grad.
const SLANT: f32 = 0.21;

struct Face {
    data: Data,
    slant: bool,
    embolden: bool,
}

/// Verweis auf eine geladene Schrift.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FaceId(usize);

/// Schrift, Kursivstellung, Größe und Zeichen.
type Key = (usize, bool, u32, u16);

/// Gezeichnetes aus den eingebauten Schriften, über das Bild hinaus: Dieselbe
/// Seite kommt mit jeder Uhrminute wieder, und Umrisse auszurichten ist auf dem
/// Pi Zero der teuerste Teil einer Textseite.
#[derive(Default)]
struct Kept {
    advances: HashMap<Key, i32>,
    bitmaps: HashMap<(Key, bool), Arc<Bitmap>>,
    bytes: usize,
}

/// Obergrenzen; darüber beginnt der Speicher von vorn.
const KEPT_BYTES: usize = 384 << 10;
const KEPT_COUNT: usize = 6000;

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

fn kept<T>(f: impl FnOnce(&mut Kept) -> T) -> T {
    f(KEPT.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default())
}

/// Gesetzte Zeichenkette ohne Umbruch, Ursprung links auf der Grundlinie.
#[derive(Clone, Debug, Default)]
pub struct Run {
    /// Schrift, Zeichen und waagerechte Lage. Die Schrift ist eine andere als
    /// die gewünschte, wo dieser ein Zeichen fehlt.
    pub glyphs: Vec<(FaceId, u16, i32)>,
    pub width: i32,
}

/// Ein Zeichen vor dem Runden auf ganze Pixel.
#[derive(Clone)]
struct Shaped {
    face: FaceId,
    id: u16,
    advance: f32,
    /// Unterschneidung nach dem Zeichen.
    kern: f32,
    dx: f32,
    digit: bool,
}

/// Eine Schrift in einer Größe. Ausgerichtet und gezeichnet wird erst, was
/// wirklich gebraucht wird; beim Suchen der Größe zählt nur die Laufweite.
#[derive(Default)]
struct Scaled {
    hinting: Option<Option<Hinting>>,
    outlines: HashMap<u16, (Option<Path>, i32)>,
    advances: HashMap<u16, i32>,
    bitmaps: HashMap<(u16, bool), Arc<Bitmap>>,
}

/// Lädt Schriften nach Bedarf und merkt sich gezeichnete Zeichen für die
/// Dauer eines Bilds.
pub struct Fonts<'a> {
    /// For the few words the layout adds itself.
    pub lang: eink_core::Lang,
    media: &'a dyn MediaView,
    faces: Vec<Face>,
    ids: HashMap<(String, bool, bool), FaceId>,
    scaled: HashMap<(FaceId, u32), Scaled>,
    shaper: ShapeContext,
    ems: HashMap<FaceId, HashMap<String, f32>>,
    heights: HashMap<FaceId, (f32, f32)>,
    /// Was an Arbeit noch übrig ist, siehe [`Fonts::begin`].
    left: u64,
    /// Gefundener Ersatz für fehlende Zeichen.
    others: HashMap<(FaceId, u32, String), Vec<Shaped>>,
}

/// Arbeit je Bild und je Element, etwa in gesetzten Zeichen. Gezählt statt
/// gestoppt: Dieselbe Seite sieht damit auf jedem Rahmen gleich aus. Die
/// aufwendigste Vorlage braucht weniger als die Hälfte, siehe `tests/last.rs`.
pub const WORK_PAGE: u64 = 500_000;
pub const WORK_ELEMENT: u64 = 300_000;

const NEW_SIZE: u64 = 400;
const NEW_GLYPH: u64 = 100;

impl<'a> Fonts<'a> {
    pub fn new(media: &'a dyn MediaView) -> Self {
        Fonts {
            lang: eink_core::Lang::De,
            media,
            faces: Vec::new(),
            ids: HashMap::new(),
            scaled: HashMap::new(),
            shaper: ShapeContext::new(),
            ems: HashMap::new(),
            heights: HashMap::new(),
            left: u64::MAX,
            others: HashMap::new(),
        }
    }

    /// Ab hier darf so viel gearbeitet werden. Danach ist alles leer, und wer
    /// sucht, ist sofort fertig; [`Fonts::spent`] sagt es.
    pub fn begin(&mut self, work: u64) {
        self.left = work;
    }

    pub fn left(&self) -> u64 {
        self.left
    }

    /// Wie [`Fonts::pay`] für bearbeitete Bildpunkte.
    pub fn pay_pixels(&mut self, pixels: u64) -> bool {
        self.pay(pixels / 128 + 1)
    }

    pub fn spent(&self) -> bool {
        self.left == 0
    }

    /// Zieht Arbeit ab; `false`, sobald nichts mehr übrig ist.
    pub fn pay(&mut self, work: u64) -> bool {
        self.left = self.left.saturating_sub(work);
        self.left > 0
    }

    pub fn face(&mut self, family: &str, bold: bool, italic: bool) -> FaceId {
        let key = (family.trim().to_lowercase(), bold, italic);
        if let Some(&id) = self.ids.get(&key) {
            return id;
        }
        let face = self.load(family.trim(), &key.0, bold, italic);
        self.faces.push(face);
        let id = FaceId(self.faces.len() - 1);
        self.ids.insert(key, id);
        id
    }

    fn load(&self, family: &str, lower: &str, bold: bool, italic: bool) -> Face {
        let plain = |data| Face { data, slant: italic, embolden: false };
        let single = |data| Face { data, slant: italic, embolden: bold };
        match lower {
            "times new roman" | "times" | "georgia" | "serif" => {
                return plain(match bold {
                    true => embedded!("EinkSerif-Bold"),
                    false => embedded!("EinkSerif-Regular"),
                })
            }
            "courier new" | "courier" | "monospace" => {
                return plain(match bold {
                    true => embedded!("EinkMono-Bold"),
                    false => embedded!("EinkMono-Regular"),
                })
            }
            "eink handschrift" => return single(embedded!("EinkHandschrift")),
            "eink rund" => return single(embedded!("EinkRund")),
            "eink schmuck" => return single(embedded!("EinkSchmuck")),
            "eink symbole" => return single(embedded!("EinkSymbole")),
            "" | "arial" | "helvetica" | "verdana" | "sans-serif" => {}
            _ => {
                let file = [family.to_string(), format!("{family}.ttf"), format!("{family}.otf")]
                    .into_iter()
                    .find_map(|name| self.media.font(&name))
                    .filter(|b| usable(b));
                if let Some(bytes) = file {
                    return Face { data: Data::Shared(bytes), slant: italic, embolden: bold };
                }
            }
        }
        match (bold, italic) {
            (true, _) => plain(embedded!("EinkSans-Bold")),
            (false, true) => {
                Face { data: embedded!("EinkSans-Italic"), slant: false, embolden: false }
            }
            (false, false) => plain(embedded!("EinkSans-Regular")),
        }
    }

    /// Breite in Schriftgrößen, ungerundet und ohne Zeichen zu bauen.
    pub fn em(&mut self, face: FaceId, text: &str) -> f32 {
        if let Some(&w) = self.ems.get(&face).and_then(|m| m.get(text)) {
            return if self.pay(2) { w } else { 0.0 };
        }
        if !self.pay(8 + text.len() as u64) {
            return 0.0;
        }
        let width: f32 = self.shape(face, 100.0, text).iter().map(|g| g.advance).sum();
        if self.spent() {
            return 0.0;
        }
        let bold = if self.faces[face.0].embolden { 0.05 * text.chars().count() as f32 } else { 0.0 };
        let width = width / 100.0 + bold;
        self.ems.entry(face).or_default().insert(text.into(), width);
        width
    }

    /// Höhe über und Tiefe unter der Grundlinie in Schriftgrößen.
    pub fn heights(&mut self, face: FaceId) -> (f32, f32) {
        if let Some(&h) = self.heights.get(&face) {
            return h;
        }
        const SIZE: u32 = 40;
        let run = self.run(face, SIZE, "Dtg0");
        let (mut up, mut down) = (0, 0);
        for (face, id, _) in run.glyphs {
            let b = self.glyph(face, SIZE, id, true);
            up = up.max(-b.top);
            down = down.max(b.top + b.height as i32);
        }
        let h = (up as f32 / SIZE as f32, down as f32 / SIZE as f32);
        // Ohne Arbeit gemessen gälte 0 auch für das nächste Element.
        if !self.spent() {
            self.heights.insert(face, h);
        }
        h
    }

    /// Setzt eine Zeile. Zeichen, die der Schrift fehlen, kommen aus einer
    /// anderen; keines verschwindet ohne Spur.
    pub fn run(&mut self, face: FaceId, size: u32, text: &str) -> Run {
        if !self.pay(8 + text.len() as u64) {
            return Run::default();
        }
        let set = self.shape(face, size as f32, text);
        let mut run = Run { glyphs: Vec::with_capacity(set.len()), width: 0 };
        for (i, g) in set.iter().enumerate() {
            run.glyphs.push((g.face, g.id, run.width + g.dx.round() as i32));
            run.width += self.advance(g.face, size, g.id);
            // Ziffern stehen untereinander, auch wenn eine Schrift "11" enger setzt.
            if !(g.digit && set.get(i + 1).is_some_and(|n| n.digit)) {
                run.width += g.kern.round() as i32;
            }
        }
        run
    }

    fn shape(&mut self, face: FaceId, size: f32, text: &str) -> Vec<Shaped> {
        let (mut set, gaps) = self.shape_in(face, size, text);
        for (at, source) in gaps.into_iter().rev() {
            let key = (face, size.to_bits(), text[source].to_string());
            let old = self.others.get(&key).cloned();
            let other = match old {
                Some(o) => o,
                // Bis zu fünf Versuche.
                None if !self.pay(120) => return Vec::new(),
                None => {
                    let o = self.stand_in(face, size, &key.2);
                    self.others.insert(key, o.clone());
                    o
                }
            };
            set.splice(at..at, other);
        }
        set
    }

    /// Setzt in genau dieser Schrift. Zweiter Wert: was ihr fehlt und wo.
    fn shape_in(
        &mut self,
        face: FaceId,
        size: f32,
        text: &str,
    ) -> (Vec<Shaped>, Vec<(usize, Range<usize>)>) {
        let (mut set, mut gaps) = (Vec::with_capacity(text.len()), Vec::new());
        let data = self.faces[face.0].data.clone();
        let Some(font) = swash::FontRef::from_index(data.bytes(), 0) else { return (set, gaps) };
        let metrics = font.glyph_metrics(&[]).scale(size);
        let bytes = text.as_bytes();
        let mut shaper = self.shaper.builder(font).size(size).build();
        shaper.add_str(text);
        shaper.shape_with(|cluster| {
            let source = cluster.source.start as usize..cluster.source.end as usize;
            if cluster.glyphs.iter().any(|g| g.id == 0) {
                gaps.push((set.len(), source));
                return;
            }
            let digit = bytes.get(source.start).is_some_and(u8::is_ascii_digit);
            set.extend(cluster.glyphs.iter().map(|g| {
                let kern = g.advance - metrics.advance_width(g.id);
                Shaped { face, id: g.id, advance: g.advance, kern, dx: g.x, digit }
            }));
        });
        (set, gaps)
    }

    /// Ersatz für etwas, das `face` nicht hat: ein gleichwertiges Zeichen
    /// derselben Schrift, sonst die Grundschrift, sonst ein Symbol, sonst ein
    /// Kästchen. Unsichtbares und unbekannte Bildchen entfallen.
    fn stand_in(&mut self, face: FaceId, size: f32, text: &str) -> Vec<Shaped> {
        let seen: String = text.chars().filter(|&c| !invisible(c)).collect();
        if seen.is_empty() {
            return Vec::new();
        }
        let bold = self.faces[face.0].embolden || self.ids.iter().any(|(k, &id)| id == face && k.1);
        let same: String = seen.chars().map(equal).collect();
        let first = seen.chars().take(1).collect();
        let (base, signs) = (self.face("", bold, false), self.face("Eink Symbole", false, false));
        for (face, text) in [(face, &same), (base, &seen), (base, &same), (signs, &seen), (signs, &first)] {
            let (set, gaps) = self.shape_in(face, size, text);
            if gaps.is_empty() && !set.is_empty() {
                return set;
            }
        }
        // Ein fremdes Bildchen im Kalendertitel ist Zierde, ein Kästchen stört.
        if seen.chars().all(|c| matches!(c, '\u{2600}'..='\u{27bf}' | '\u{1f000}'..='\u{1faff}')) {
            log::debug!("symbol missing in all fonts: {seen}");
            return Vec::new();
        }
        let boxed = self.face("", false, false);
        let data = self.faces[boxed.0].data.clone();
        let advance = swash::FontRef::from_index(data.bytes(), 0)
            .map_or(size, |f| f.glyph_metrics(&[]).scale(size).advance_width(0));
        vec![Shaped { face: boxed, id: 0, advance, kern: 0.0, dx: 0.0, digit: false }]
    }

    fn advance(&mut self, face: FaceId, size: u32, id: u16) -> i32 {
        if let Some(&a) = self.scaled.get(&(face, size)).and_then(|s| s.advances.get(&id)) {
            return a;
        }
        // Ausrichten ist teuer, eine neue Größe erst recht. Gezählt auch, wenn
        // die Laufweite von einem früheren Bild noch da ist.
        let new = !self.scaled.contains_key(&(face, size));
        if !self.pay(if new { NEW_SIZE } else { NEW_GLYPH }) {
            return 0;
        }
        let key = self.key(face, size, id);
        let old = key.and_then(|k| kept(|c| c.advances.get(&k).copied()));
        let advance = old.unwrap_or_else(|| {
            let extra = if self.faces[face.0].embolden { embolden_by(size) } else { 0 };
            let a = self.outline(face, size, id).1;
            a + if a > 0 { extra } else { 0 }
        });
        if let Some(k) = key.filter(|_| old.is_none()) {
            kept(|c| {
                if c.advances.len() >= KEPT_COUNT {
                    c.advances.clear();
                }
                c.advances.insert(k, advance);
            });
        }
        self.scaled.entry((face, size)).or_default().advances.insert(id, advance);
        advance
    }

    /// Bild eines Zeichens. `hard`: ohne Kantenglättung. Lage und Laufweite sind
    /// in beiden Fällen gleich.
    pub fn glyph(&mut self, face: FaceId, size: u32, id: u16, hard: bool) -> Arc<Bitmap> {
        let at = (id, hard);
        if let Some(b) = self.scaled.get(&(face, size)).and_then(|s| s.bitmaps.get(&at)) {
            return b.clone();
        }
        // Gezählt auch, wenn das Zeichen von einem früheren Bild noch da ist.
        if !self.pay(32 + u64::from(size) * u64::from(size) / 32) {
            return Arc::default();
        }
        let key = self.key(face, size, id).map(|k| (k, hard));
        let old = key.and_then(|k| kept(|c| c.bitmaps.get(&k).cloned()));
        let bitmap = old.clone().unwrap_or_else(|| {
            let extra = if self.faces[face.0].embolden { embolden_by(size) } else { 0 };
            let path = self.outline(face, size, id).0.as_ref();
            let b = path.map_or_else(Bitmap::default, |p| fill(p, hard));
            Arc::new(if extra > 0 { b.widened(extra as usize) } else { b })
        });
        if let Some(k) = key.filter(|_| old.is_none()) {
            kept(|c| {
                c.bytes += bitmap.data.len() + 80;
                if c.bytes > KEPT_BYTES {
                    c.bitmaps.clear();
                    c.bytes = bitmap.data.len() + 80;
                }
                c.bitmaps.insert(k, bitmap.clone());
            });
        }
        self.scaled.entry((face, size)).or_default().bitmaps.insert(at, bitmap.clone());
        bitmap
    }

    /// Nur eingebaute Schriften bleiben, ihre Adresse ist fest.
    fn key(&self, face: FaceId, size: u32, id: u16) -> Option<Key> {
        let f = &self.faces[face.0];
        match f.data {
            Data::Static(b) if !f.embolden => Some((b.as_ptr() as usize, f.slant, size, id)),
            _ => None,
        }
    }

    fn outline(&mut self, face: FaceId, size: u32, id: u16) -> &(Option<Path>, i32) {
        let f = &self.faces[face.0];
        let Scaled { hinting: h, outlines, .. } = self.scaled.entry((face, size)).or_default();
        outlines.entry(id).or_insert_with(|| {
            let h = h.get_or_insert_with(|| hinting(f.data.bytes(), size));
            outline(f, size, id, h.as_ref())
        })
    }

    /// Umriss ohne Rasterausrichtung, für frei gedrehten Text.
    pub fn free_outline(&mut self, face: FaceId, size: u32, id: u16) -> Option<Path> {
        if !self.pay(NEW_GLYPH + u64::from(size) * u64::from(size) / 32) {
            return None;
        }
        let f = &self.faces[face.0];
        let path = outline(f, size, id, None).0?;
        if !f.embolden {
            return Some(path);
        }
        let mut b = PathBuilder::new();
        for i in 0..=embolden_by(size) {
            b.push_path(&path.clone().transform(Transform::from_translate(i as f32, 0.0))?);
        }
        b.finish()
    }
}

/// Steuerzeichen, Verbinder und Farbtöne von Emojis: allein nichts zu sehen.
fn invisible(c: char) -> bool {
    c.is_control() && c != '\t'
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}' | '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0000}'..='\u{e0fff}')
}

/// Zeichen, das dasselbe sagt und häufiger vorhanden ist. Der Halbgeviertstrich
/// ist so breit und so hoch wie ein Minus.
fn equal(c: char) -> char {
    match c {
        '\u{2212}' => '–',
        '\u{2010}' | '\u{2011}' => '-',
        '\t' | '\u{a0}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}' => ' ',
        '\u{2018}' | '\u{2019}' | '\u{2032}' => '\'',
        '\u{2033}' => '"',
        c => c,
    }
}

fn embolden_by(size: u32) -> i32 {
    (size as i32 / 20).max(1)
}

/// Weiter als so viele Schriftgrößen reicht kein ehrliches Zeichen. Schützt
/// Speicher und Zeit vor kaputten oder böswilligen Dateien.
const REACH: f32 = 6.0;

fn oversized(path: &Path, size: u32) -> bool {
    let (b, max) = (path.bounds(), REACH * size as f32);
    !(b.left() > -max && b.top() > -max && b.right() < max && b.bottom() < max)
}

/// Zeichen, ohne die deutsche Texte Lücken bekommen.
const GERMAN: &str = "ÄÖÜäöüß";

/// Welche davon der Schrift fehlen. `None`: keine lesbare Schrift.
pub fn font_gaps(bytes: &[u8]) -> Option<String> {
    if !usable(bytes) {
        return None;
    }
    let map = swash::FontRef::from_index(bytes, 0)?.charmap();
    Some(GERMAN.chars().filter(|&c| map.map(c) == 0).collect())
}

/// Aufwand, den eine Schrift machen darf: Punkte je Zeichen und in der ganzen
/// Probe. Schmuckschriften mit rauen Kanten kommen auf wenige Tausend je Zeichen.
const GLYPH_POINTS: usize = 40_000;
const ALL_POINTS: usize = 3_000_000;

/// Nur gegen Endlosschleifen. Eine gute Schrift braucht auf dem Pi Zero
/// Sekunden, unter Last auch einmal eine Minute.
const PATIENCE: Duration = Duration::from_secs(300);

fn broken() -> Say {
    say!(de: "Die Datei lässt sich nicht als Schrift lesen. Vermutlich ist sie beschädigt.", en: "This file can’t be read as a font. It’s probably damaged.")
}

fn slow() -> Say {
    say!(de: "Die Prüfung der Schrift hat zu lange gedauert. Versuch es später noch einmal.", en: "Checking the font took too long. Try again later.")
}

/// Prüft eine fremde Datei auf dem Weg des Renderers: setzt und zeichnet die
/// gebräuchlichen Zeichen, abseits des eigenen Fadens. Begrenzt ist der Aufwand,
/// die Zeit nur für den Fall, dass die Probe nie endet. Liefert
/// die fehlenden deutschen Zeichen, sonst den Grund der Ablehnung.
pub fn check_font(bytes: Arc<Vec<u8>>) -> std::result::Result<String, Say> {
    check_within(bytes, PATIENCE, || {})
}

/// `each` läuft vor jedem Zeichen, für Tests.
fn check_within(
    bytes: Arc<Vec<u8>>,
    patience: Duration,
    each: impl Fn() + Send + 'static,
) -> std::result::Result<String, Say> {
    let (send, receive) = mpsc::channel();
    std::thread::Builder::new()
        .name("schriftprobe".into())
        .spawn(move || {
            let _ = send.send(probe(bytes, each));
        })
        .map_err(|_| say!(de: "Die Schrift lässt sich gerade nicht prüfen. Versuch es noch einmal.", en: "The font can’t be checked right now. Try again."))?;
    // Stürzt die Probe ab, endet der Kanal ohne Antwort.
    let answer = receive.recv_timeout(patience).map_err(|e| match e {
        mpsc::RecvTimeoutError::Timeout => slow(),
        mpsc::RecvTimeoutError::Disconnected => broken(),
    })?;
    answer.ok_or_else(broken)?
}

/// `None`: unlesbar.
fn probe(bytes: Arc<Vec<u8>>, each: impl Fn()) -> Option<std::result::Result<String, Say>> {
    let missing = font_gaps(&bytes)?;
    let data = Data::Shared(bytes);
    let face = Face { data: data.clone(), slant: false, embolden: false };
    let map = swash::FontRef::from_index(data.bytes(), 0)?.charmap();
    let mut shaper = ShapeContext::new();
    let (mut ink, mut letters, mut points) = (false, false, 0);
    for size in [16, 200] {
        let hinting = hinting(data.bytes(), size);
        let wanted = (' '..='~').chain('\u{a0}'..='\u{17f}').chain("–—„“‚‘’…€".chars());
        for c in wanted {
            let id = map.map(c);
            if id == 0 {
                continue;
            }
            each();
            let font = swash::FontRef::from_index(data.bytes(), 0)?;
            let mut s = shaper.builder(font).size(size as f32).build();
            s.add_str(c.encode_utf8(&mut [0; 4]));
            s.shape_with(|_| {});
            let (path, advance) = raw_outline(&face, size, id, hinting.as_ref());
            if advance.unsigned_abs() > REACH as u32 * size
                || path.as_ref().is_some_and(|p| oversized(p, size))
            {
                return Some(Err(say!(de: "Diese Schrift hat übergroße Zeichen und kann nicht benutzt werden.", en: "This font has oversized characters and can’t be used.")));
            }
            let many = path.as_ref().map_or(0, |p| p.points().len());
            points += many;
            if many > GLYPH_POINTS || points > ALL_POINTS {
                return Some(Err(say!(de: "Diese Schrift ist zu fein gezeichnet und würde den Rahmen ausbremsen.", en: "This font is drawn in too much detail and would slow the frame down.")));
            }
            if let Some(p) = path {
                ink |= !fill(&p, true).data.is_empty();
                letters |= c.is_alphanumeric();
            }
        }
    }
    Some(match ink && letters {
        true => Ok(missing),
        false => Err(say!(de: "Diese Datei enthält weder Buchstaben noch Ziffern (zum Beispiel eine Symbolschrift).", en: "This file has neither letters nor numbers (a symbol font, for example).")),
    })
}

fn usable(bytes: &[u8]) -> bool {
    swash::FontRef::from_index(bytes, 0).is_some()
        && skrifa::FontRef::new(bytes)
            .is_ok_and(|f| OutlineGlyphCollection::new(&f).format().is_some())
}

/// Zwei Verfahren für zwei Richtungen, beide für 1 Bit.
///
/// Die Hinweise in der Schrift setzen waagerechte Striche und Höhen gut, runden
/// aber senkrechte Striche nicht auf ganze Pixel. Der automatische Weg macht
/// alle senkrechten Striche gleich breit, die waagerechten dafür zu dünn. Beide
/// verschieben nur Punkte desselben Umrisses, also kommt x vom einen und y vom
/// anderen.
struct Hinting {
    x: HintingInstance,
    y: HintingInstance,
}

fn hinting(bytes: &[u8], size: u32) -> Option<Hinting> {
    let font = skrifa::FontRef::new(bytes).ok()?;
    let glyphs = font.outline_glyphs();
    let with = |engine| {
        let options = HintingOptions { engine, target: Target::Mono };
        let size = Size::new(size as f32);
        HintingInstance::new(&glyphs, size, LocationRef::default(), options).ok()
    };
    Some(Hinting { x: with(Engine::Auto(None))?, y: with(Engine::AutoFallback)? })
}

/// Umriss mit y nach unten und Laufweite in Pixeln, ohne Übergrößen (Schriften
/// aus Sicherung oder Gleichlauf sind nicht geprüft).
fn outline(face: &Face, size: u32, id: u16, hinting: Option<&Hinting>) -> (Option<Path>, i32) {
    let (path, advance) = raw_outline(face, size, id, hinting);
    let max = REACH as i32 * size as i32;
    (path.filter(|p| !oversized(p, size)), advance.clamp(-max, max))
}

fn raw_outline(face: &Face, size: u32, id: u16, hinting: Option<&Hinting>) -> (Option<Path>, i32) {
    let Ok(font) = skrifa::FontRef::new(face.data.bytes()) else { return (None, 0) };
    let px = Size::new(size as f32);
    let gid = GlyphId::from(id);
    let linear =
        font.glyph_metrics(px, LocationRef::default()).advance_width(gid).unwrap_or(0.0);
    let Some(glyph) = font.outline_glyphs().get(gid) else {
        return (None, linear.round() as i32);
    };
    let draw = |settings: DrawSettings<'_>| {
        let mut pen = Pen::default();
        glyph.draw(settings, &mut pen).ok().map(|m| (pen, m.advance_width))
    };
    let hinted = hinting.and_then(|h| {
        let (mut x, advance) = draw(DrawSettings::hinted(&h.x, false))?;
        if let Some((y, _)) = draw(DrawSettings::hinted(&h.y, false)) {
            x.take_heights(&y);
        }
        Some((x, advance))
    });
    let plain = || draw(DrawSettings::unhinted(px, LocationRef::default()));
    let Some((pen, advance)) = hinted.or_else(plain) else {
        return (None, linear.round() as i32);
    };
    let slant = if face.slant { -SLANT } else { 0.0 };
    let path = pen
        .path()
        .and_then(|p| p.transform(Transform::from_row(1.0, 0.0, slant, 1.0, 0.0, 0.0)));
    (path, advance.unwrap_or(linear).round() as i32)
}

/// Sammelt einen Umriss; je Schritt bis zu drei Punkte.
#[derive(Default)]
struct Pen(Vec<(Verb, [(f32, f32); 3])>);

#[derive(Clone, Copy, PartialEq)]
enum Verb {
    Move,
    Line,
    Quad,
    Curve,
    Close,
}

impl Pen {
    /// Übernimmt die Höhen eines gleich gebauten Umrisses.
    fn take_heights(&mut self, other: &Pen) {
        let same = self.0.len() == other.0.len()
            && self.0.iter().zip(&other.0).all(|(a, b)| a.0 == b.0);
        if same {
            for (a, b) in self.0.iter_mut().zip(&other.0) {
                for (p, q) in a.1.iter_mut().zip(&b.1) {
                    p.1 = q.1;
                }
            }
        }
    }

    fn path(&self) -> Option<Path> {
        let mut b = PathBuilder::new();
        for &(verb, [p, q, r]) in &self.0 {
            match verb {
                Verb::Move => b.move_to(p.0, -p.1),
                Verb::Line => b.line_to(p.0, -p.1),
                Verb::Quad => b.quad_to(p.0, -p.1, q.0, -q.1),
                Verb::Curve => b.cubic_to(p.0, -p.1, q.0, -q.1, r.0, -r.1),
                Verb::Close => b.close(),
            }
        }
        b.finish()
    }

    fn add(&mut self, verb: Verb, points: [(f32, f32); 3]) {
        self.0.push((verb, points));
    }
}

const NONE: (f32, f32) = (0.0, 0.0);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add(Verb::Move, [(x, y), NONE, NONE]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.add(Verb::Line, [(x, y), NONE, NONE]);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.add(Verb::Quad, [(cx, cy), (x, y), NONE]);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.add(Verb::Curve, [(cx0, cy0), (cx1, cy1), (x, y)]);
    }
    fn close(&mut self) {
        self.add(Verb::Close, [NONE; 3]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eink_core::testing::DirMedia;

    /// Breite des ersten Strichs links in der Zeile `up` Pixel über der
    /// Grundlinie.
    fn stem(b: &Bitmap, up: i32) -> usize {
        let row = (-up - b.top) as usize;
        let line = &b.data[row * b.width..(row + 1) * b.width];
        line.iter().skip_while(|&&v| v == 0).take_while(|&&v| v == 255).count()
    }

    #[test]
    fn stems_have_the_same_width() {
        let media = DirMedia::new(".");
        let mut fonts = Fonts::new(&media);
        // Sehr groß fällt ein Pixel Unterschied nicht mehr auf.
        for (bold, to, slack) in [(false, 58, 0), (true, 58, 0), (false, 200, 1), (true, 200, 1)] {
            let face = fonts.face("", bold, false);
            for size in 10..=to {
                for hard in [true, false] {
                    for group in ["HTILE", "hnml"] {
                        let widths: Vec<usize> = group
                            .chars()
                            .map(|c| {
                                let id = fonts.run(face, size, &c.to_string()).glyphs[0].1;
                                stem(&fonts.glyph(face, size, id, hard), size as i32 / 4)
                            })
                            .collect();
                        let (min, max) = (widths.iter().min(), widths.iter().max());
                        let gap = max.unwrap() - min.unwrap();
                        assert!(gap <= slack, "{size} px {bold} {hard} {group}: {widths:?}");
                        assert!(min > Some(&0), "{size} px {group}: Strich nicht deckend");
                    }
                }
            }
        }
    }

    #[test]
    fn glyphs_look_the_same_everywhere_in_a_line() {
        let media = DirMedia::new(".");
        let mut fonts = Fonts::new(&media);
        let face = fonts.face("", false, false);
        let run = fonts.run(face, 13, "nnnnnnnn");
        let steps: Vec<i32> = run.glyphs.windows(2).map(|p| p[1].2 - p[0].2).collect();
        assert!(steps.windows(2).all(|p| p[0] == p[1]), "{steps:?}");
    }

    #[test]
    fn digits_share_one_width() {
        let media = DirMedia::new(".");
        let mut fonts = Fonts::new(&media);
        for (family, bold) in [("", false), ("", true), ("Georgia", true), ("Courier New", true)] {
            let face = fonts.face(family, bold, false);
            for size in 10..=200 {
                let widths: Vec<i32> = ["00:00", "11:11", "14:47", "20:58"]
                    .iter()
                    .map(|t| fonts.run(face, size, t).width)
                    .collect();
                assert!(widths.iter().all(|&w| w == widths[0]), "{family} {size}: {widths:?}");
            }
        }
    }

    #[test]
    fn uploaded_files_are_checked() {
        let good: &[u8] = include_bytes!("../fonts/EinkSans-Regular.ttf");
        assert_eq!(font_gaps(good).as_deref(), Some(""));
        assert_eq!(check_font(Arc::new(good.to_vec())), Ok(String::new()));
        for junk in [&b"\0\x01\0\0rest"[..], b"OTTO", b"", &good[..600]] {
            assert!(check_font(Arc::new(junk.to_vec())).is_err(), "{}", junk.len());
        }
        // Beschädigte Fassungen dürfen abgelehnt werden, aber nie abstürzen.
        for step in [97, 1009, 4001] {
            let mut bad = good.to_vec();
            bad.iter_mut().skip(1024).step_by(step).for_each(|b| *b ^= 0xff);
            let _ = check_font(Arc::new(bad));
        }
    }

    #[test]
    fn a_slow_machine_does_not_make_a_font_broken() {
        let good = Arc::new(include_bytes!("../fonts/EinkSchmuck.ttf").to_vec());
        // Langsames Gerät: Die Prüfung dauert, kommt aber durch.
        let slow = || std::thread::sleep(Duration::from_millis(2));
        assert!(check_within(good.clone(), PATIENCE, slow).is_ok());
        // Reißt die Zeit doch, ist die Datei nicht schuld.
        let stuck = || std::thread::sleep(Duration::from_millis(50));
        assert_eq!(check_within(good.clone(), Duration::from_millis(20), stuck), Err(super::slow()));
        assert_eq!(check_within(good, PATIENCE, || panic!("Absturz")), Err(broken()));
        assert_eq!(check_font(Arc::new(b"kein Font".to_vec())), Err(broken()));
    }

    #[test]
    fn embedded_fonts_cover_german_and_signs() {
        let media = DirMedia::new(".");
        let mut fonts = Fonts::new(&media);
        let wanted = "ÄÖÜäöüßéèñçşłžőŒ€°·…–—„“‚‘’«»→←↑↓☐☑•×−±§²³½";
        for (family, bold, italic) in [
            ("", false, false),
            ("", true, false),
            ("", false, true),
            ("Times New Roman", false, false),
            ("Georgia", true, false),
            ("monospace", false, false),
            ("Courier New", true, false),
        ] {
            let face = fonts.face(family, bold, italic);
            for c in wanted.chars() {
                let run = fonts.run(face, 20, &c.to_string());
                assert_eq!(run.glyphs.len(), 1, "{c} {family}");
                assert_eq!(run.glyphs[0].0, face, "{c} {family}: aus der eigenen Schrift");
            }
        }
    }

    /// Jede Schrift einer mitgelieferten Vorlage ist eingebaut und hat alle
    /// Zeichen, die dort stehen.
    #[test]
    fn templates_use_embedded_fonts_and_their_signs() {
        fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                match p.is_dir() {
                    true => files(&p, out),
                    false if p.extension().is_some_and(|x| x == "json") => out.push(p),
                    false => {}
                }
            }
        }
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../eink-web/assets/templates");
        let (mut all, mut seen) = (Vec::new(), 0);
        files(dir.as_ref(), &mut all);
        let media = DirMedia::new(".");
        let mut fonts = Fonts::new(&media);
        let sans: &[u8] = include_bytes!("../fonts/EinkSans-Regular.ttf");
        for path in all {
            let v: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            for p in v["elements"].as_array().into_iter().flatten().map(|e| &e["properties"]) {
                let family = p["fontFamily"].as_str().unwrap_or("");
                let face = fonts.face(family, false, false);
                let plain = ["", "arial", "helvetica", "verdana", "sans-serif"];
                assert!(
                    fonts.faces[face.0].data.bytes() != sans
                        || plain.contains(&family.to_lowercase().as_str()),
                    "{}: Schrift {family:?} ist nicht eingebaut", path.display()
                );
                for name in ["text", "content", "label", "title", "emptyText", "doneText"] {
                    for c in p[name].as_str().unwrap_or("").chars().filter(|&c| !invisible(c)) {
                        let run = fonts.run(face, 40, &c.to_string());
                        assert!(
                            !run.glyphs.is_empty() && run.glyphs.iter().all(|g| g.0 == face),
                            "{}: {c:?} fehlt in {family:?}", path.display()
                        );
                        seen += 1;
                    }
                }
            }
        }
        assert!(seen > 1000, "keine Vorlagen gefunden");
    }

    /// Kein Zeichen verschwindet, in keiner Schrift: Aus −1° wurde einmal 1°.
    #[test]
    fn no_sign_is_lost_in_any_font() {
        let media = DirMedia::new(".");
        let mut fonts = Fonts::new(&media);
        let families = ["", "Georgia", "Courier New", "Eink Handschrift", "Eink Rund", "Eink Schmuck", "Eink Symbole"];
        for family in families {
            for (bold, italic) in [(false, false), (true, false), (false, true)] {
                let face = fonts.face(family, bold, italic);
                for c in "°−–—„“”‚‘’€ÄÖÜäöüß→☐☑½×☕Ж漢1aZ".chars() {
                    let run = fonts.run(face, 40, &c.to_string());
                    let ink = run.glyphs.iter().any(|&(f, id, _)| {
                        fonts.glyph(f, 40, id, true).data.iter().any(|&v| v > 0)
                    });
                    assert!(ink && run.width > 0, "{c} {family} {bold} {italic}: {run:?}");
                    let wide = fonts.em(face, &c.to_string()) * 40.0;
                    assert!((wide - run.width as f32).abs() <= 3.0, "{c} {family}: {wide} {}", run.width);
                }
                // Das Minus kommt aus derselben Schrift, wenn sie einen Strich hat.
                let own = fonts.run(face, 40, "−").glyphs[0].0 == face;
                assert!(own || family == "Eink Symbole", "{family}");
                let (minus, plain) = (fonts.run(face, 40, "−1°"), fonts.run(face, 40, "1°"));
                assert!(minus.width > plain.width + 8, "{family}");
                // Unsichtbares hinterlässt kein Kästchen.
                assert_eq!(fonts.run(face, 40, "a\u{200b}\u{fe0f}b").glyphs.len(), 2, "{family}");
            }
        }
    }
}
