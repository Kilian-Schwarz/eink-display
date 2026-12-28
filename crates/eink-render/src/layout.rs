//! Setzt Zeilen, Spalten und Symbole in eine Box und sucht die Größe.

use eink_core::Lang;
use crate::canvas::Area;
use crate::font::{FaceId, Fonts, Run};
use crate::icon::Icon;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VAlign {
    #[default]
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Text(String),
    Icon(Icon),
    /// Balken in der Zeile: Anteil und Breite in Schriftgrößen.
    Bar(f32, f32),
    /// Nur zum Messen: der breiteste dieser Texte, als ein Wort.
    Widest(&'static [&'static str]),
    /// Stelle der Uhr und Ziffer, so breit wie die breiteste Ziffer.
    Digit(u8, u8),
}

/// Ziffern in Zellen stehen als eigene Zeichen im Text; [`Setter::words`] macht
/// daraus [`Piece::Digit`]. So geht die Uhrzeit durch alle Anordnungen.
const DIGITS: u32 = 0xF_0000;

pub fn digit_char(unit: u8, digit: u8) -> char {
    char::from_u32(DIGITS + u32::from(unit) * 10 + u32::from(digit)).unwrap_or('0')
}

fn as_digit(c: char) -> Option<(u8, u8)> {
    let n = u32::from(c).checked_sub(DIGITS).filter(|n| *n < 60)?;
    Some(((n / 10) as u8, (n % 10) as u8))
}

/// Text ohne Leerzeichen, Ziffern in Zellen herausgelöst.
fn split_digits(bit: &str, span: &Span, out: &mut Vec<Span>) {
    let mut rest = bit;
    while let Some((at, c, d)) = rest.char_indices().find_map(|(i, c)| Some((i, c, as_digit(c)?))) {
        if at > 0 {
            out.push(Span { piece: Piece::Text(rest[..at].into()), ..span.clone() });
        }
        out.push(Span { piece: Piece::Digit(d.0, d.1), ..span.clone() });
        rest = &rest[at + c.len_utf8()..];
    }
    if !rest.is_empty() {
        out.push(Span { piece: Piece::Text(rest.into()), ..span.clone() });
    }
}

/// Stück einer Zeile. `scale` ist relativ zur Schriftgröße des Elements.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub piece: Piece,
    pub scale: f32,
    pub bold: bool,
}

pub fn text(s: impl Into<String>) -> Span {
    Span { piece: Piece::Text(s.into()), scale: 1.0, bold: false }
}

pub fn bold(s: impl Into<String>) -> Span {
    Span { bold: true, ..text(s) }
}

pub fn icon(i: Icon, scale: f32) -> Span {
    Span { piece: Piece::Icon(i), scale, bold: false }
}

impl Span {
    pub fn scaled(self, scale: f32) -> Self {
        Span { scale, ..self }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Cell {
    pub spans: Vec<Span>,
    pub align: Align,
    /// Nimmt den Rest der Breite und bricht um.
    pub grow: bool,
}

impl Cell {
    pub fn new(spans: Vec<Span>) -> Self {
        Cell { spans, ..Default::default() }
    }

    pub fn right(self) -> Self {
        Cell { align: Align::Right, ..self }
    }

    pub fn grow(self) -> Self {
        Cell { grow: true, ..self }
    }
}

#[derive(Clone, Debug)]
pub enum Kind {
    Line(Vec<Span>),
    /// Zeilen mit gleicher Zellenzahl teilen sich die Spaltenbreiten.
    Cells(Vec<Cell>),
    /// Anteil, Beschriftung rechts.
    Bar(f32, Option<String>),
    Rule,
    /// Blöcke nebeneinander.
    Side(Side),
}

#[derive(Clone, Debug)]
pub struct Side {
    pub parts: Vec<Block>,
    /// Abstand in Schriftgrößen.
    pub gap: f32,
    pub how: Beside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beside {
    /// So breit wie der Inhalt, auf einer Grundlinie.
    Baseline,
    /// So breit wie der Inhalt, auf gleicher Mitte.
    Middle,
    /// Gleich breite Karten über die ganze Breite.
    Equal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Zählt für „+n weitere“.
    Item,
    /// Gehört zum Eintrag darüber.
    Detail,
    /// Steht nie allein am Ende.
    Heading,
    /// Überschrift des ganzen Elements, geht über alle Spalten.
    Title,
}

impl Role {
    fn is_heading(self) -> bool {
        matches!(self, Role::Heading | Role::Title)
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub kind: Kind,
    pub role: Role,
    /// Abstand davor in Schriftgrößen.
    pub gap: f32,
    pub max_lines: usize,
    /// Eine neue Spalte beginnt hier nur zur Not.
    pub sticky: bool,
    /// Fließtext: kein einzelnes Wort in der letzten Zeile.
    pub tidy: bool,
}

impl Row {
    pub fn line(spans: Vec<Span>) -> Self {
        Row { kind: Kind::Line(spans), role: Role::Detail, gap: 0.0, max_lines: usize::MAX, sticky: false, tidy: false }
    }

    pub fn cells(cells: Vec<Cell>) -> Self {
        Row { kind: Kind::Cells(cells), role: Role::Item, gap: 0.0, max_lines: 2, sticky: false, tidy: false }
    }

    pub fn of(kind: Kind) -> Self {
        Row { kind, role: Role::Detail, gap: 0.0, max_lines: usize::MAX, sticky: false, tidy: false }
    }

    pub fn role(self, role: Role) -> Self {
        Row { role, ..self }
    }

    pub fn gap(self, gap: f32) -> Self {
        Row { gap, ..self }
    }

    pub fn max_lines(self, max_lines: usize) -> Self {
        Row { max_lines, ..self }
    }
}

/// So viele Zeilen und Zeichen eines Elements werden gesetzt. In lesbarer
/// Schrift fasst das größte Display weniger.
const MAX_ROWS: usize = 300;
const MAX_TEXT: usize = 5000;

/// Kürzt auf `left` Zeichen und endet dann auf „…“. Eine Ziffer der Uhr kostet
/// so viel wie zwanzig Zeichen, alles andere als Text fünf.
fn cap_spans(spans: &mut Vec<Span>, left: &mut usize) {
    for i in 0..spans.len() {
        let cost = match &mut spans[i].piece {
            Piece::Text(t) => {
                let (mut used, mut end) = (0, None);
                for (at, c) in t.char_indices() {
                    used += if as_digit(c).is_some() { 20 } else { 1 };
                    if used > *left {
                        end = Some(at);
                        break;
                    }
                }
                if let Some(at) = end {
                    t.truncate(at);
                    t.push('…');
                }
                used
            }
            _ => 5,
        };
        *left = left.saturating_sub(cost);
        if *left == 0 {
            spans.truncate(i + 1);
            return;
        }
    }
}

/// Inhalt eines Elements.
#[derive(Clone, Debug, Default)]
pub struct Block {
    pub rows: Vec<Row>,
    /// Symbol links neben allen Zeilen, Größe in Schriftgrößen.
    pub aside: Option<(Icon, f32)>,
    /// Die Zeilen fließen in so viele Spalten; 0 und 1 heißen eine.
    pub columns: usize,
}

impl Block {
    pub fn rows(rows: Vec<Row>) -> Self {
        Block { rows, ..Default::default() }
    }

    pub fn lines(s: &str) -> Self {
        Block::rows(s.split('\n').take(MAX_ROWS + 1).map(|l| Row::line(vec![text(l)])).collect())
    }

    /// Mehr, als je auf ein Display passt, kommt nicht in die Suche nach Größe
    /// und Umbruch: Deren Zeit wächst mit dem Text, und den bestimmt, wer die
    /// Seite schreibt.
    pub fn cap(&mut self) {
        let mut left = MAX_TEXT;
        self.cap_to(&mut left);
    }

    fn cap_to(&mut self, left: &mut usize) {
        self.rows.truncate(MAX_ROWS);
        let mut kept = 0;
        for row in &mut self.rows {
            if *left == 0 {
                break;
            }
            kept += 1;
            match &mut row.kind {
                Kind::Line(spans) => cap_spans(spans, left),
                Kind::Cells(cells) => cells.iter_mut().for_each(|c| cap_spans(&mut c.spans, left)),
                Kind::Side(s) => s.parts.iter_mut().for_each(|p| p.cap_to(left)),
                Kind::Bar(_, label) => {
                    let mut spans: Vec<Span> = label.take().map(text).into_iter().collect();
                    cap_spans(&mut spans, left);
                    *label = spans.pop().and_then(|s| match s.piece {
                        Piece::Text(t) => Some(t),
                        _ => None,
                    });
                }
                Kind::Rule => {}
            }
        }
        self.rows.truncate(kept);
    }

    pub fn is_empty(&self) -> bool {
        self.rows.iter().all(|r| match &r.kind {
            Kind::Line(spans) => spans
                .iter()
                .all(|s| matches!(&s.piece, Piece::Text(t) if t.trim().is_empty())),
            _ => false,
        })
    }

    pub fn items(&self) -> usize {
        self.rows.iter().filter(|r| r.role == Role::Item).count()
    }

    /// Höchstens `keep` Einträge, danach „+n weitere“.
    fn shortened(&self, keep: usize, l: Lang) -> Block {
        let mut left = keep;
        let mut rows = Vec::new();
        for row in &self.rows {
            if row.role == Role::Item {
                if left == 0 {
                    break;
                }
                left -= 1;
            }
            rows.push(row.clone());
        }
        while rows.last().is_some_and(|r| r.role.is_heading()) {
            rows.pop();
        }
        let more = format!("+{}\u{a0}{}", self.items() - keep, l.pick("weitere", "more"));
        rows.push(Row::line(vec![text(more)]).gap(0.1));
        Block { rows, aside: self.aside, columns: self.columns }
    }

    /// Gleiche Form, jede Ziffer als 0. Die Größe einer Uhr hängt dadurch nicht
    /// von der Uhrzeit ab.
    pub fn neutral(&self) -> Block {
        let mut b = self.clone();
        let each = |spans: &mut Vec<Span>| {
            for s in spans {
                if let Piece::Text(t) = &mut s.piece {
                    *t = t.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
                }
            }
        };
        for row in &mut b.rows {
            match &mut row.kind {
                Kind::Line(spans) => each(spans),
                Kind::Cells(cells) => cells.iter_mut().for_each(|c| each(&mut c.spans)),
                Kind::Side(s) => s.parts.iter_mut().for_each(|p| *p = p.neutral()),
                _ => {}
            }
        }
        b
    }
}

#[derive(Clone, Debug)]
pub struct Style {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    pub align: Align,
    pub valign: VAlign,
}

#[derive(Clone, Debug)]
pub enum Mark {
    Glyphs { x: i32, y: i32, face: FaceId, size: u32, run: Run },
    Icon { x: i32, y: i32, size: u32, icon: Icon },
    Bar { area: Area, ratio: f32 },
    Rule(Area),
    /// Hier steht eine Ziffer der Uhr, welche auch immer. Wird nicht gemalt.
    Cell { area: Area, unit: u8 },
}

/// Gesetzter Inhalt, Ursprung links oben in der Box.
#[derive(Clone, Debug, Default)]
pub struct Placed {
    pub marks: Vec<Mark>,
    /// Welche davon zu Überschriften gehören.
    pub headings: Vec<std::ops::Range<usize>>,
    /// Bemalte Fläche.
    pub ink: Area,
    /// Höhe der Versalien über der ersten und Grundlinie der letzten Zeile.
    pub(crate) cap_top: i32,
    pub(crate) base: i32,
    pub(crate) lines: usize,
    /// Rechtes Ende der breitesten Zeile.
    pub(crate) extent: i32,
    /// Unterkante der letzten Zeile samt Durchschuss.
    pub(crate) end: f32,
    /// Je Zeile des Blocks: Oberkante und erste Marke.
    pub(crate) tops: Vec<(f32, usize)>,
    /// Gesetzte Einträge und solche mit „…“.
    pub items: usize,
    pub trimmed: usize,
    /// Ein einzelnes Wort steht in der letzten Zeile.
    pub(crate) orphan: bool,
    /// Ein Wort musste getrennt werden.
    pub(crate) split: bool,
    /// Eine Zeile endet auf „…“.
    pub(crate) cut: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Shrink,
    Grow,
    Ellipsis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Shrunk,
    Grown,
    Truncated,
}

pub struct Setter<'f, 'm> {
    pub fonts: &'f mut Fonts<'m>,
    pub hard: bool,
    pub style: Style,
    /// Bis hierher darf eine Tabelle schrumpfen, die sonst nicht in die Breite
    /// passt; für die Höhe gilt weiter die kleinste erlaubte Größe.
    pub least: u32,
    /// Nur schätzen: Breiten linear, Höhen aus den Maßen der Schrift. Für den
    /// Vergleich von Anordnungen, zeichnet keine Zeichen.
    pub rough: bool,
    pub trial: Trial,
}

/// Wofür gerade gesetzt wird.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trial {
    /// Zum Zeichnen.
    #[default]
    No,
    /// Nur, ob es ungetrennt in diese Höhe passt. Sobald nicht, ist Schluss,
    /// das Ergebnis trägt dann `split`.
    Fits(i32),
    /// Nur die Höhe, ohne „…“.
    Height,
}

struct Part {
    x: i32,
    what: What,
}

enum What {
    Run(FaceId, u32, Run),
    Icon(Icon, u32),
    Bar(f32, u32, i32),
    /// Lage gegenüber Zeilenanfang und Grundlinie.
    Cell(Area, u8),
}

#[derive(Default)]
struct Word {
    parts: Vec<Part>,
    width: i32,
    /// Leerraum davor, falls das Wort nicht am Zeilenanfang steht.
    space: i32,
    size: u32,
    /// Ausgangstext, um zu trennen oder zu kürzen.
    source: Vec<Span>,
}

impl Word {
    fn is_dot(&self) -> bool {
        matches!(&self.source[..], [Span { piece: Piece::Text(t), .. }] if t == "·")
    }
}

#[derive(Default)]
struct Line {
    parts: Vec<Part>,
    width: i32,
    size: u32,
    words: usize,
}

fn px(size: u32, scale: f32) -> u32 {
    ((size as f32 * scale).round() as u32).max(1)
}

fn em(size: u32, factor: f32) -> i32 {
    (size as f32 * factor).round() as i32
}

impl Setter<'_, '_> {
    fn face(&mut self, bold: bool) -> FaceId {
        self.fonts.face(&self.style.family, bold || self.style.bold, self.style.italic)
    }

    fn run(&mut self, face: FaceId, size: u32, text: &str) -> Run {
        if self.rough {
            let width = self.fonts.em(face, text) * size as f32;
            return Run { glyphs: Vec::new(), width: width.round() as i32 };
        }
        self.fonts.run(face, size, text)
    }

    /// Der breiteste Text in genau dieser Größe. Runden auf ganze Pixel kann
    /// die Reihenfolge ändern, deshalb messen alle, die nah dran sind.
    fn widest(&mut self, face: FaceId, size: u32, all: &[&str]) -> Run {
        let ems: Vec<f32> = all.iter().map(|t| self.fonts.em(face, t)).collect();
        let most = ems.iter().copied().fold(0.0, f32::max);
        if self.rough {
            return Run { glyphs: Vec::new(), width: (most * size as f32).ceil() as i32 };
        }
        let near = all.iter().zip(&ems).filter(|(_, &e)| e * size as f32 + 6.0 >= most * size as f32);
        let mut best = Run::default();
        for (t, _) in near {
            let run = self.fonts.run(face, size, t);
            if run.width > best.width {
                best = run;
            }
        }
        best
    }

    /// Breite der Zelle, Versatz und Lauf der Ziffer, gemeinsame Fläche aller zehn.
    fn digit(&mut self, face: FaceId, size: u32, digit: u8) -> (i32, i32, Run, Area) {
        const ALL: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
        let runs = ALL.map(|t| self.run(face, size, t));
        let width = runs.iter().map(|r| r.width).max().unwrap_or(0);
        let mut ink = Area::default();
        for run in &runs {
            let shift = (width - run.width) / 2;
            for &(face, id, dx) in &run.glyphs {
                let b = self.fonts.glyph(face, size, id, self.hard);
                let at = Area { x: shift + dx + b.left, y: b.top, w: b.width as i32, h: b.height as i32 };
                ink = ink.union(at);
            }
        }
        if self.rough {
            let (up, down) = self.fonts.heights(face);
            ink = Area { x: 0, y: -em(size, up), w: width, h: em(size, up) + em(size, down) };
        }
        let run = runs.into_iter().nth(usize::from(digit.min(9))).unwrap_or_default();
        (width, (width - run.width) / 2, run, ink)
    }

    fn word(&mut self, source: Vec<Span>, space: i32, size: u32) -> Word {
        let mut w = Word { space, ..Default::default() };
        for span in &source {
            let s = px(size, span.scale);
            match &span.piece {
                Piece::Text(t) => {
                    let face = self.face(span.bold);
                    let run = self.run(face, s, t);
                    let width = run.width;
                    w.parts.push(Part { x: w.width, what: What::Run(face, s, run) });
                    w.width += width;
                    w.size = w.size.max(s);
                }
                Piece::Widest(all) => {
                    let face = self.face(span.bold);
                    let run = self.widest(face, s, all);
                    let width = run.width;
                    w.parts.push(Part { x: w.width, what: What::Run(face, s, run) });
                    w.width += width;
                    w.size = w.size.max(s);
                }
                Piece::Digit(unit, digit) => {
                    let face = self.face(span.bold);
                    let (width, shift, run, ink) = self.digit(face, s, *digit);
                    w.parts.push(Part { x: w.width, what: What::Cell(ink, *unit) });
                    w.parts.push(Part { x: w.width + shift, what: What::Run(face, s, run) });
                    w.width += width;
                    w.size = w.size.max(s);
                }
                Piece::Icon(i) => {
                    w.parts.push(Part { x: w.width, what: What::Icon(*i, s) });
                    w.width += s as i32;
                    w.size = w.size.max((s as f32 * 0.85) as u32);
                }
                Piece::Bar(ratio, width) => {
                    let width = em(size, *width);
                    w.parts.push(Part { x: w.width, what: What::Bar(*ratio, s, width) });
                    w.width += width;
                    w.size = w.size.max(s);
                }
            }
        }
        w.source = source;
        w
    }

    fn words(&mut self, spans: &[Span], size: u32) -> Vec<Word> {
        let mut words = Vec::new();
        let mut open: Vec<Span> = Vec::new();
        let mut space = 0;
        for span in spans {
            let Piece::Text(t) = &span.piece else {
                open.push(span.clone());
                continue;
            };
            let mut blank = None;
            for (i, bit) in t.split(' ').enumerate() {
                if i > 0 {
                    if !open.is_empty() {
                        let w = self.word(std::mem::take(&mut open), space, size);
                        words.push(w);
                        space = 0;
                    }
                    space += *blank.get_or_insert_with(|| {
                        let face = self.face(span.bold);
                        self.run(face, px(size, span.scale), " ").width
                    });
                }
                if !bit.is_empty() {
                    split_digits(bit, span, &mut open);
                }
            }
        }
        if !open.is_empty() {
            let w = self.word(open, space, size);
            words.push(w);
        }
        words
    }

    /// Bricht um. Zweiter Wert: ein Wort war zu breit, dritter: gekürzt.
    fn wrap(
        &mut self,
        spans: &[Span],
        size: u32,
        width: i32,
        max: usize,
    ) -> (Vec<Line>, bool, bool) {
        let words = self.words(spans, size);
        self.wrap_words(words, spans, size, width, max)
    }

    fn wrap_words(
        &mut self,
        words: Vec<Word>,
        spans: &[Span],
        size: u32,
        width: i32,
        max: usize,
    ) -> (Vec<Line>, bool, bool) {
        // Mehr Zeilen, als sicher in die Höhe passen.
        let most = match self.trial {
            Trial::Fits(h) => {
                let least = spans.iter().map(|s| px(size, s.scale)).min().unwrap_or(size);
                (h as f32 / (least as f32 * 0.85)) as usize + 4
            }
            _ => usize::MAX,
        };
        let mut queue: std::collections::VecDeque<Word> = words.into();
        let mut lines: Vec<Vec<Word>> = vec![Vec::new()];
        let mut used = 0;
        let mut split = false;
        while let Some(word) = queue.pop_front() {
            let first = lines.last().is_none_or(Vec::is_empty);
            if first && word.is_dot() && !queue.is_empty() {
                continue;
            }
            let need = if first { word.width } else { word.space + word.width };
            if used + need <= width {
                used += need;
                if let Some(l) = lines.last_mut() {
                    l.push(word);
                }
                continue;
            }
            if !first {
                if lines.len() > max {
                    break;
                }
                if lines.len() > most {
                    return (Vec::new(), true, false);
                }
                // Ein Trennpunkt hat am Zeilenende nichts zu trennen.
                if let Some(l) = lines.last_mut().filter(|l| l.last().is_some_and(Word::is_dot)) {
                    l.pop();
                }
                lines.push(Vec::new());
                used = 0;
                queue.push_front(word);
                continue;
            }
            split = true;
            if matches!(self.trial, Trial::Fits(_)) {
                return (Vec::new(), true, false);
            }
            let (head, tail) = self.split_word(word, size, width);
            if let Some(tail) = tail {
                queue.push_front(tail);
            }
            if let Some(l) = lines.last_mut() {
                l.push(head);
            }
            used = width;
        }
        let cut = lines.len() > max;
        if cut {
            lines.truncate(max.max(1));
            if let Some(last) = lines.pop_if(|_| self.trial != Trial::Height) {
                let short = self.with_dots(last, size, width);
                lines.push(short);
            }
        }
        (lines.into_iter().map(join).collect(), split, cut)
    }

    /// Wie `wrap`, aber ohne ein einzelnes Wort in der letzten Zeile, solange
    /// die Zeilenzahl gleich bleibt.
    fn wrap_tidy(&mut self, spans: &[Span], size: u32, width: i32, max: usize) -> (Vec<Line>, bool, bool, bool) {
        let (lines, split, cut) = self.wrap(spans, size, width, max);
        let lonely = |l: &[Line]| l.len() > 1 && l.last().is_some_and(|l| l.words == 1);
        let words: usize = lines.iter().map(|l| l.words).sum();
        if split || cut || words < 4 || !lonely(&lines) {
            return (lines, split, cut, false);
        }
        let mut narrow = lines.iter().map(|l| l.width).max().unwrap_or(0) - 1;
        let words = self.words(spans, size);
        for _ in 0..1000 {
            if narrow * 5 <= width * 3 {
                break;
            }
            if !self.fonts.pay(1 + words.len() as u64 / 16) {
                break;
            }
            // Erst nur rechnen, gesetzt wird das Ergebnis.
            let Some((count, last, widest)) = flow(&words, narrow).filter(|f| f.0 == lines.len()) else { break };
            if last != 1 {
                return (self.wrap_words(words, spans, size, narrow, usize::MAX).0, false, false, false);
            }
            debug_assert!(count > 1);
            narrow = widest.min(narrow) - 1;
        }
        (lines, split, cut, true)
    }

    /// Trennt ein zu breites Wort nach dem letzten passenden Zeichen.
    fn split_word(&mut self, word: Word, size: u32, width: i32) -> (Word, Option<Word>) {
        let mut x = 0;
        for (i, span) in word.source.iter().enumerate() {
            let one = self.word_within(vec![span.clone()], size, width - x);
            if x + one.width <= width {
                x += one.width;
                continue;
            }
            let Piece::Text(t) = &span.piece else {
                if i == 0 {
                    break;
                }
                let head = self.word(word.source[..i].to_vec(), word.space, size);
                let tail = self.word(word.source[i..].to_vec(), 0, size);
                return (head, Some(tail));
            };
            // Von einem langen Wort zählt nur der Anfang bis zum Rand.
            let near = self.reach(span, size, width - x).unwrap_or(t.len());
            let ends: Vec<usize> = t[..near].char_indices().map(|(at, _)| at).skip(1).collect();
            let fits = ends.partition_point(|&end| {
                let face = self.fonts.face(
                    &self.style.family,
                    span.bold || self.style.bold,
                    self.style.italic,
                );
                x + self.run(face, px(size, span.scale), &t[..end]).width <= width
            });
            let at = match (fits, i, ends.first()) {
                (0, 0, Some(&first)) => first,
                (0, 0, None) => break,
                (0, ..) => 0,
                _ => ends[fits - 1],
            };
            let mut head = word.source[..i].to_vec();
            if at > 0 {
                head.push(Span { piece: Piece::Text(t[..at].into()), ..span.clone() });
            }
            let mut tail = vec![Span { piece: Piece::Text(t[at..].into()), ..span.clone() }];
            tail.extend_from_slice(&word.source[i + 1..]);
            let head = self.word(head, word.space, size);
            return (head, Some(self.word_within(tail, size, width)));
        }
        (word, None)
    }

    /// Bis wohin ein langer Text sicher breiter ist als `width`. `None`: Er ist
    /// kurz oder passt vielleicht.
    fn reach(&mut self, span: &Span, size: u32, width: i32) -> Option<usize> {
        let Piece::Text(t) = &span.piece else { return None };
        if t.len() <= 32 {
            return None;
        }
        let (face, s) = (self.face(span.bold), px(size, span.scale));
        let mut chars = 8;
        while let Some((at, _)) = t.char_indices().nth(chars) {
            // Etwas Luft: Unterschneidung kann ein Stück zurückgehen.
            if self.run(face, s, &t[..at]).width > width.saturating_add(s as i32) {
                return Some(at);
            }
            chars *= 2;
        }
        None
    }

    /// Wie `word`. Ist schon der Anfang breiter als `width`, bleibt es dabei:
    /// Das Wort wird ohnehin getrennt, und dafür genügt sein Text.
    fn word_within(&mut self, source: Vec<Span>, size: u32, width: i32) -> Word {
        match source.first().and_then(|s| self.reach(s, size, width)) {
            Some(_) => Word { width: i32::MAX / 4, size, source, ..Default::default() },
            None => self.word(source, 0, size),
        }
    }

    /// Hängt „…“ an und kürzt, bis es passt.
    fn with_dots(&mut self, mut line: Vec<Word>, size: u32, width: i32) -> Vec<Word> {
        while let Some(last) = line.pop() {
            let before: i32 = line
                .iter()
                .enumerate()
                .map(|(i, w)| w.width + if i > 0 { w.space } else { 0 })
                .sum::<i32>()
                + if line.is_empty() { 0 } else { last.space };
            let mut source = last.source.clone();
            loop {
                let style = source.last().cloned().unwrap_or_else(|| text(""));
                let mut with = source.clone();
                match with.last_mut().map(|s| &mut s.piece) {
                    Some(Piece::Text(t)) => {
                        let kept = t.trim_end_matches([',', '.', ':', ';', '-', '–']).len();
                        t.truncate(kept);
                        t.push('…');
                    }
                    _ => with.push(Span { piece: Piece::Text("…".into()), ..style }),
                }
                let word = self.word(with, last.space, size);
                if before + word.width <= width {
                    line.push(word);
                    return line;
                }
                let several = source.len() > 1;
                match source.last_mut().map(|s| &mut s.piece) {
                    Some(Piece::Text(t)) if t.chars().count() > 1 => {
                        t.pop();
                    }
                    Some(_) if several => {
                        source.pop();
                    }
                    _ => break,
                }
            }
        }
        let dots = self.word(vec![text("…")], 0, size);
        vec![dots]
    }

    /// Setzt den Inhalt in der Schriftgröße `size`, höchstens `max` Zeilen.
    fn place(&mut self, block: &Block, size: u32, width: i32, max: usize) -> Placed {
        if block.columns > 1 {
            return self.place_columns(block, size, width);
        }
        // Neben einem Symbol stehen die Zeilen links, ausgerichtet wird beides
        // zusammen.
        let align = self.style.align;
        if block.aside.is_some() && align != Align::Left {
            self.style.align = Align::Left;
            let mut out = self.place(block, size, width, max);
            self.style.align = align;
            out.shift(aligned(align, out.extent, width).max(0), 0);
            return out;
        }
        let mut out = Placed { cap_top: i32::MAX, ..Default::default() };
        let mut indent = 0;
        if let Some((icon, scale)) = block.aside {
            let s = px(size, scale).min(width.max(1) as u32 / 2 + 1);
            out.marks.push(Mark::Icon { x: 0, y: 0, size: s, icon });
            indent = s as i32 + em(size, 0.4);
        }
        let width = (width - indent).max(1);
        let columns = self.columns(block, size, width);
        let mut y = 0.0f32;
        for row in &block.rows {
            if out.lines >= max {
                break;
            }
            y += row.gap * size as f32;
            out.tops.push((y, out.marks.len()));
            out.items += usize::from(row.role == Role::Item);
            let left = max - out.lines;
            match &row.kind {
                Kind::Line(spans) => {
                    let most = row.max_lines.min(left);
                    let (lines, split, cut) = if row.tidy {
                        let (lines, split, cut, orphan) = self.wrap_tidy(spans, size, width, most);
                        out.orphan |= orphan;
                        (lines, split, cut)
                    } else {
                        self.wrap(spans, size, width, most)
                    };
                    out.split |= split;
                    out.cut |= cut;
                    let first = out.marks.len();
                    for line in lines {
                        let x = aligned(self.style.align, line.width, width);
                        y = out.push_line(line, indent + x, y, size);
                    }
                    if row.role.is_heading() {
                        out.headings.push(first..out.marks.len());
                    }
                }
                Kind::Cells(cells) => {
                    let most = row.max_lines.min(left);
                    let start = y;
                    let mut end = y;
                    let mut lines = 0;
                    let cols = columns.iter().find(|c| c.widths.len() == cells.len());
                    let Some(cols) = cols else { continue };
                    if cols.stacked {
                        for grow in [false, true] {
                            let spans = stacked(cells, grow);
                            if spans.is_empty() {
                                continue;
                            }
                            let (l, split, cut) = self.wrap(&spans, size, width, most);
                            out.split |= split;
                            out.trimmed += usize::from(cut);
                            for line in l {
                                let x = aligned(self.style.align, line.width, width);
                                y = out.push_line(line, indent + x, y, size);
                            }
                        }
                        continue;
                    }
                    let before = out.lines;
                    for (cell, &(x, w)) in cells.iter().zip(&cols.widths) {
                        let mut cy = start;
                        let most = if cell.grow { most } else { 1 };
                        let (l, split, cut) = self.wrap(&cell.spans, size, w, most);
                        // Titel dürfen auf „…“ enden, eine Zahl nicht: 21,… sagt nichts.
                        out.split |= split || cut && !cell.grow;
                        out.trimmed += usize::from(cut);
                        lines = lines.max(l.len());
                        for line in l {
                            let dx = aligned(cell.align, line.width, w);
                            cy = out.push_line(line, indent + x + dx, cy, size);
                        }
                        end = end.max(cy);
                    }
                    out.lines = before + lines;
                    y = end;
                }
                Kind::Bar(ratio, label) => {
                    let label = label.as_ref().map(|t| {
                        self.word(vec![text(t.clone())], 0, size)
                    });
                    let room = label.as_ref().map_or(0, |l| l.width + em(size, 0.5));
                    let bar = (width - room).max(size as i32);
                    let area = bar_area(indent, y.round() as i32, bar, size);
                    let mut line = Line { size, width, ..Default::default() };
                    if let Some(l) = label {
                        // Rechtsbündig, damit der Balken nicht springt.
                        let dx = width - l.width;
                        line.parts.extend(l.parts.into_iter().map(|p| Part { x: p.x + dx, ..p }));
                    }
                    out.marks.push(Mark::Bar { area, ratio: *ratio });
                    out.ink = out.ink.union(area);
                    y = out.push_line(line, indent, y, size);
                }
                Kind::Rule => {
                    let h = (size as i32 / 14).max(1);
                    let area = Area { x: indent, y: y.round() as i32, w: width, h };
                    out.marks.push(Mark::Rule(area));
                    out.ink = out.ink.union(area);
                    y += h as f32;
                }
                Kind::Side(side) => y = self.place_side(side, size, width, indent, y, &mut out),
            }
        }
        out.end = y;
        if indent > 0 {
            out.align_aside();
        }
        self.finish_ink(&mut out);
        out
    }

    fn place_side(
        &mut self,
        side: &Side,
        size: u32,
        width: i32,
        x: i32,
        y: f32,
        out: &mut Placed,
    ) -> f32 {
        let n = side.parts.len().max(1) as i32;
        let gap = em(size, side.gap);
        let align = self.style.align;
        let (mut parts, total) = if side.how == Beside::Equal {
            let each = ((width - gap * (n - 1)) / n).max(1);
            let parts: Vec<_> =
                side.parts.iter().map(|b| (self.place(b, size, each, usize::MAX), each)).collect();
            (parts, width)
        } else {
            self.style.align = Align::Left;
            let parts: Vec<_> = side
                .parts
                .iter()
                .map(|b| {
                    let p = self.place(b, size, 1 << 14, usize::MAX);
                    let w = p.extent;
                    (p, w)
                })
                .collect();
            self.style.align = align;
            let total = parts.iter().map(|p| p.1).sum::<i32>() + gap * (n - 1);
            (parts, total)
        };
        out.split |= total > width;
        let line = |p: &Placed| match side.how {
            Beside::Baseline => p.base,
            Beside::Middle => (p.cap_top + p.base) / 2,
            Beside::Equal => 0,
        };
        let lowest = parts.iter().map(|(p, _)| line(p)).max().unwrap_or(0);
        let mut x = x + aligned(align, total, width).max(0);
        let (mut end, mut lines) = (y, 0);
        for (p, w) in &mut parts {
            let dy = y.round() as i32 + lowest - line(p);
            p.shift(x, dy);
            end = end.max(p.end + dy as f32);
            lines = lines.max(p.lines);
            x += *w + gap;
        }
        for (p, _) in parts {
            out.absorb(p);
        }
        out.lines += lines;
        end
    }

    /// Verteilt die Zeilen auf Spalten, jede möglichst gleich hoch.
    fn place_columns(&mut self, block: &Block, size: u32, width: i32) -> Placed {
        let n = block.columns as i32;
        let gap = em(size, 1.3);
        let each = ((width - gap * (n - 1)) / n).max(1);
        let titles = block.rows.iter().take_while(|r| r.role == Role::Title).count();
        let one = |rows: &[Row]| Block { rows: rows.to_vec(), aside: None, columns: 1 };
        let mut out = if titles > 0 {
            self.place(&one(&block.rows[..titles]), size, width, usize::MAX)
        } else {
            Placed { cap_top: i32::MAX, ..Default::default() }
        };
        let rows = &block.rows[titles..];
        let Some(first) = rows.first() else { return out };
        let mut body = self.place(&one(rows), size, each, usize::MAX);
        if body.tops.len() < rows.len() {
            return body;
        }
        // Zeilen, vor denen eine Spalte beginnen darf.
        let starts = |sticky: bool| -> Vec<usize> {
            (1..rows.len())
                .filter(|&i| rows[i].role != Role::Detail && !rows[i - 1].role.is_heading())
                .filter(|&i| sticky || !rows[i].sticky)
                .collect()
        };
        let tops: Vec<f32> = body.tops.iter().map(|t| t.0).chain([body.end]).collect();
        let loose = split_even(&tops, &starts(true), n as usize);
        let clean = split_even(&tops, &starts(false), n as usize);
        let breaks = if clean.1 <= loose.1 * 1.3 { clean.0 } else { loose.0 };
        out.split |= breaks.len() + 1 < n as usize;
        let down = if titles > 0 { (out.end + first.gap.max(0.2) * size as f32).round() } else { 0.0 };
        let mut from = 0;
        let mut end = 0.0f32;
        for (col, to) in breaks.iter().copied().chain([rows.len()]).enumerate() {
            let dx = col as i32 * (each + gap);
            let dy = (down - tops[from]).round();
            let last = body.tops.get(to).map_or(body.marks.len(), |t| t.1);
            for m in &mut body.marks[body.tops[from].1..last] {
                m.shift(dx, dy as i32);
            }
            let low = if to < rows.len() { tops[to] - rows[to].gap * size as f32 } else { tops[to] };
            end = end.max(low + dy);
            from = to;
        }
        let extent = body.extent + (each + gap) * breaks.len() as i32;
        body.ink = Area::default();
        body.base = body.marks.iter().map(Mark::bottom).max().unwrap_or(0);
        body.cap_top += (down - tops[0]).round() as i32;
        self.finish_ink(&mut body);
        let lines = body.lines;
        out.absorb(body);
        (out.end, out.extent) = (end, out.extent.max(extent));
        out.lines += lines;
        out
    }

    fn columns(&mut self, block: &Block, size: u32, width: i32) -> Vec<Columns> {
        let gap = em(size, 0.55).max(4);
        let mut tables: Vec<(Vec<i32>, Vec<bool>)> = Vec::new();
        for row in &block.rows {
            let Kind::Cells(cells) = &row.kind else { continue };
            let at = tables.iter().position(|t| t.0.len() == cells.len()).unwrap_or_else(|| {
                tables.push((vec![0; cells.len()], vec![false; cells.len()]));
                tables.len() - 1
            });
            for (i, cell) in cells.iter().enumerate() {
                let words = self.words(&cell.spans, size);
                let natural: i32 = words.iter().map(|w| w.space + w.width).sum();
                tables[at].0[i] = tables[at].0[i].max(natural);
                tables[at].1[i] |= cell.grow;
            }
        }
        tables
            .into_iter()
            .map(|(mut widths, grow)| {
                // Leere Spalten kosten keinen Abstand.
                let gaps: Vec<i32> =
                    widths.iter().map(|&w| if w > 0 { gap } else { 0 }).collect();
                let last = widths.iter().rposition(|&w| w > 0).unwrap_or(0);
                let spacing: i32 = gaps.iter().take(last).sum();
                let fixed: i32 =
                    widths.iter().zip(&grow).filter(|(_, g)| !**g).map(|(w, _)| w).sum();
                let growing = grow.iter().filter(|g| **g).count() as i32;
                let rest = width - fixed - spacing;
                let mut stacked = false;
                if growing > 0 {
                    let each = rest / growing;
                    for (w, _) in widths.iter_mut().zip(&grow).filter(|(_, g)| **g) {
                        stacked |= *w > each && each * 5 < width * 2;
                        *w = (*w).min(each).max(1);
                    }
                }
                let total: i32 = widths.iter().sum::<i32>() + spacing;
                let mut x = aligned(self.style.align, total, width).max(0);
                let widths = widths
                    .iter()
                    .zip(&gaps)
                    .map(|(&w, &g)| {
                        let at = x;
                        x += w + g;
                        // Zu breite Tabellen melden sich über getrennte Wörter.
                        (at, w.min(width - at).max(1))
                    })
                    .collect();
                Columns { widths, stacked }
            })
            .collect()
    }

    /// Misst, was wirklich bemalt wird.
    fn finish_ink(&mut self, p: &mut Placed) {
        for m in &p.marks {
            match m {
                Mark::Glyphs { x, y, face, size, run } if self.rough => {
                    let (up, down) = self.fonts.heights(*face);
                    let (up, down) = (em(*size, up), em(*size, down));
                    p.ink = p.ink.union(Area { x: *x, y: y - up, w: run.width, h: up + down });
                }
                Mark::Glyphs { x, y, size, run, .. } => {
                    for &(face, id, dx) in &run.glyphs {
                        let b = self.fonts.glyph(face, *size, id, self.hard);
                        let ink = Area {
                            x: x + dx + b.left,
                            y: y + b.top,
                            w: b.width as i32,
                            h: b.height as i32,
                        };
                        p.ink = p.ink.union(ink);
                    }
                }
                Mark::Icon { x, y, size, .. } => {
                    let s = *size as i32;
                    p.ink = p.ink.union(Area { x: *x, y: *y, w: s, h: s });
                }
                Mark::Bar { area, .. } | Mark::Rule(area) | Mark::Cell { area, .. } => {
                    p.ink = p.ink.union(*area);
                }
            }
        }
        if p.cap_top == i32::MAX {
            p.cap_top = p.ink.y;
            p.base = p.ink.y + p.ink.h;
        }
    }

    /// Sucht Größe und Umfang für eine Box. `floor` ist die kleinste erlaubte
    /// Größe.
    pub fn fit(
        &mut self,
        block: &Block,
        area: (i32, i32),
        size: u32,
        floor: u32,
        fit: Fit,
        steady: bool,
    ) -> (Placed, u32, Outcome) {
        let neutral = steady.then(|| block.neutral());
        self.fit_as(block, neutral.as_ref(), area, size, floor, fit, None)
    }

    /// Kleinste Fläche, in der `block` die Größe `size` behält: gleich breit und
    /// höher, sonst breiter.
    pub fn need(&mut self, block: &Block, size: u32, area: (i32, i32)) -> (i32, i32) {
        let block = block.neutral();
        let p = self.place(&block, size, area.0.max(1), usize::MAX);
        if !p.split && !p.cut {
            return (area.0, p.ink.h.max(area.1));
        }
        let align = std::mem::take(&mut self.style.align);
        let wide = self.place(&block, size, 1 << 14, usize::MAX);
        self.style.align = align;
        // Karten und Spalten füllen jede Breite, da hilft nur mehr davon.
        let w = if wide.extent > 4000 { area.0 * 3 / 2 } else { wide.extent + 2 };
        let p = self.place(&block, size, w, usize::MAX);
        (w, p.ink.h.max(area.1))
    }

    /// Wie `fit`; die Größe richtet sich nach `probe`, falls es einen gibt, und
    /// die Suche beginnt bei `near`.
    #[allow(clippy::too_many_arguments)]
    pub fn fit_as(
        &mut self,
        block: &Block,
        probe: Option<&Block>,
        area: (i32, i32),
        size: u32,
        floor: u32,
        fit: Fit,
        near: Option<u32>,
    ) -> (Placed, u32, Outcome) {
        let (w, h) = (area.0.max(1), area.1.max(1));
        let floor = floor.clamp(1, size);
        let steady = probe.is_some();
        let probe = probe.unwrap_or(block);
        let good = |p: &Placed| p.ink.h <= h && !p.split && !p.cut;
        let trial = Trial::Fits(h);

        // Weit über der Schätzung lohnt der Versuch in voller Größe nicht.
        let near = near.filter(|&n| fit == Fit::Shrink && floor < size && n * 5 < size * 4);
        if near.is_none() {
            let first = match fit {
                Fit::Grow => self.place(probe, size, w, usize::MAX),
                _ => self.attempt(trial, probe, size, w, usize::MAX),
            };
            let outcome = match fit {
                Fit::Grow if first.ink.h > h => Some(Outcome::Grown),
                Fit::Grow => Some(Outcome::Ok),
                _ => good(&first).then_some(Outcome::Ok),
            };
            if let Some(outcome) = outcome {
                let placed = if steady { self.place(block, size, w, usize::MAX) } else { first };
                return (placed, size, outcome);
            }
        }
        let mut at = size;
        if fit == Fit::Shrink {
            let (mut lo, mut hi) = (floor, size);
            // lo passt vielleicht, hi passt nicht.
            let mut best = None;
            let mut next = near.map(|n| (n.clamp(lo, hi - 1), 1));
            while lo < hi {
                let mid = next.map_or((lo + hi) / 2, |n| n.0.clamp(lo, hi - 1));
                let fits = good(&self.attempt(trial, probe, mid, w, usize::MAX));
                if fits {
                    best = Some(mid);
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
                // In wachsenden Schritten weg von der Schätzung, bis es kippt.
                next = next.and_then(|(_, step)| match (fits, best) {
                    (true, _) if hi == size => Some((mid + step, step * 2)),
                    (false, None) => Some((mid.saturating_sub(step), step * 2)),
                    _ => None,
                });
            }
            if let Some(mut s) = best {
                let mut placed = self.place(block, s, w, usize::MAX);
                // Etwas kleiner ist besser als ein Wort allein in der Zeile.
                if placed.orphan && !steady {
                    let least = floor.max(s - s / 12);
                    let better = (least..s).rev().find_map(|s| {
                        let p = self.attempt(trial, block, s, w, usize::MAX);
                        (good(&p) && !p.orphan).then_some((p, s))
                    });
                    if let Some(b) = better {
                        (placed, s) = b;
                    }
                }
                return (placed, s, Outcome::Shrunk);
            }
            at = floor;
            let table = !steady && block.columns < 2 && self.least < floor;
            let any = Trial::Fits(i32::MAX);
            if table && self.attempt(any, block, floor, w, usize::MAX).split {
                let fits = (self.least..floor)
                    .rev()
                    .find(|&s| !self.attempt(any, block, s, w, usize::MAX).split);
                at = fits.unwrap_or(floor);
            }
        }
        if steady {
            // Eine abgeschnittene Uhrzeit ist schlimmer als eine, die übersteht.
            let align = std::mem::take(&mut self.style.align);
            let natural = self.place(probe, at, 1 << 14, usize::MAX).ink;
            self.style.align = align;
            let placed = self.place(block, at, w.max(natural.x + natural.w + 2), usize::MAX);
            return (placed, at, Outcome::Shrunk);
        }
        let full = self.place(block, at, w, usize::MAX);
        if full.ink.h <= h {
            // Nur ein überlanges Wort, das jetzt getrennt ist.
            let outcome = if at < size { Outcome::Shrunk } else { Outcome::Ok };
            return (full, at, outcome);
        }
        let mut keep = block.items();
        if keep > MANY {
            let low = |s: &mut Self, n| s.attempt(Trial::Height, &block.shortened(n, s.fonts.lang), at, w, usize::MAX).ink.h <= h;
            keep = keep.min(self.first_not(1, keep - 1, low) + 2);
        }
        for keep in (1..keep).rev() {
            let placed = self.place(&block.shortened(keep, self.fonts.lang), at, w, usize::MAX);
            if placed.ink.h <= h {
                return (placed, at, Outcome::Truncated);
            }
        }
        // Spalten lassen sich nicht zeilenweise kürzen.
        let single = Block { columns: 1, ..block.clone() };
        let mut lines = if block.columns > 1 { block.rows.len() * 2 } else { full.lines };
        if lines > MANY {
            let low = |s: &mut Self, n| s.attempt(Trial::Height, &single, at, w, n).ink.h <= h;
            lines = lines.min(self.first_not(1, lines, low) + 2);
        }
        loop {
            lines = lines.saturating_sub(1).max(1);
            let placed = self.place(&single, at, w, lines);
            if placed.ink.h <= h || lines == 1 {
                return (placed, at, Outcome::Truncated);
            }
        }
    }

    fn attempt(&mut self, trial: Trial, block: &Block, size: u32, width: i32, max: usize) -> Placed {
        self.trial = trial;
        let out = self.place(block, size, width, max);
        self.trial = Trial::No;
        out
    }

    /// Erste Zahl in `from..to`, für die `ok` nicht gilt, sonst `to`.
    fn first_not(&mut self, mut from: usize, mut to: usize, ok: impl Fn(&mut Self, usize) -> bool) -> usize {
        while from < to {
            let mid = (from + to) / 2;
            if ok(self, mid) {
                from = mid + 1;
            } else {
                to = mid;
            }
        }
        from
    }

    /// Senkrechte Lage in einer Box der Höhe `h`.
    pub fn offset(&self, p: &Placed, h: i32) -> i32 {
        let natural = match self.style.valign {
            VAlign::Top => 0,
            VAlign::Middle => (h - (p.base - p.cap_top)) / 2 - p.cap_top,
            VAlign::Bottom => h - p.ink.y - p.ink.h,
        };
        // Hinein, was hineinpasst; sonst oben bündig.
        let lowest = h - p.ink.y - p.ink.h;
        natural.min(lowest).max(-p.ink.y)
    }
}

/// Ab so vielen Zeilen oder Einträgen lohnt es, den Umfang zu halbieren statt
/// einzeln zu kürzen.
const MANY: usize = 24;

/// Wie [`Setter::wrap_words`], nur gerechnet: Zeilen, Wörter in der letzten,
/// breiteste. `None`: Ein Wort ist zu breit.
fn flow(words: &[Word], width: i32) -> Option<(usize, usize, i32)> {
    let (mut lines, mut count, mut used, mut widest) = (1, 0, 0, 0);
    let mut last: Option<&Word> = None;
    for (i, word) in words.iter().enumerate() {
        if count > 0 && used + word.space + word.width > width {
            // Ein Trennpunkt am Zeilenende entfällt.
            if let Some(dot) = last.filter(|w| w.is_dot()) {
                used -= dot.width + if count > 1 { dot.space } else { 0 };
            }
            widest = widest.max(used);
            (lines, count, used) = (lines + 1, 0, 0);
        }
        if count == 0 {
            if word.is_dot() && i + 1 < words.len() {
                continue;
            }
            if word.width > width {
                return None;
            }
            used = word.width;
        } else {
            used += word.space + word.width;
        }
        count += 1;
        last = Some(word);
    }
    Some((lines, count, widest.max(used)))
}

struct Columns {
    /// Lage und Breite.
    widths: Vec<(i32, i32)>,
    /// Zu schmal für Spalten: feste Zellen in einer Zeile, Rest darunter.
    stacked: bool,
}

fn stacked(cells: &[Cell], grow: bool) -> Vec<Span> {
    let mut spans = Vec::new();
    for cell in cells.iter().filter(|c| c.grow == grow && !c.spans.is_empty()) {
        if !spans.is_empty() {
            spans.push(text(" "));
        }
        spans.extend(cell.spans.iter().cloned());
    }
    spans
}

/// Teilt Zeilen an erlaubten Stellen in höchstens `n` Spalten, so dass die
/// höchste möglichst niedrig ist. Liefert die Stellen und deren Höhe.
fn split_even(tops: &[f32], starts: &[usize], n: usize) -> (Vec<usize>, f32) {
    let all = tops.len() - 1;
    let ends: Vec<usize> = starts.iter().copied().chain([all]).collect();
    let fill = |limit: f32| -> (Vec<usize>, f32) {
        let (mut breaks, mut from, mut most) = (Vec::new(), 0, 0.0f32);
        for (i, &end) in ends.iter().enumerate() {
            let next = ends.get(i + 1).copied();
            let over = next.is_none_or(|e| tops[e] - tops[from] > limit);
            if over {
                most = most.max(tops[end] - tops[from]);
                if end != all {
                    breaks.push(end);
                }
                from = end;
            }
        }
        (breaks, most)
    };
    let total = tops[all] - tops[0];
    // Bis zur Mitte jedes Eintrags ist jede sinnvolle Höhe dabei.
    (0..=40)
        .map(|i| fill(total * (1.0 / n as f32 + i as f32 / 40.0)))
        .find(|(b, _)| b.len() < n)
        .unwrap_or((Vec::new(), total))
}

fn bar_area(x: i32, top: i32, w: i32, size: u32) -> Area {
    let h = em(size, 0.72).max(6);
    Area { x, y: top + em(size, 0.95) - h, w, h }
}

fn aligned(align: Align, inner: i32, outer: i32) -> i32 {
    match align {
        Align::Left => 0,
        Align::Center => (outer - inner) / 2,
        Align::Right => outer - inner,
    }
}

fn join(words: Vec<Word>) -> Line {
    let mut line = Line { words: words.len(), ..Default::default() };
    for (i, w) in words.into_iter().enumerate() {
        if i > 0 {
            line.width += w.space;
        }
        let at = line.width;
        line.parts.extend(w.parts.into_iter().map(|p| Part { x: p.x + at, ..p }));
        line.width += w.width;
        line.size = line.size.max(w.size);
    }
    line
}

impl Mark {
    fn shift(&mut self, dx: i32, dy: i32) {
        let (x, y) = match self {
            Mark::Glyphs { x, y, .. } | Mark::Icon { x, y, .. } => (x, y),
            Mark::Bar { area, .. } | Mark::Rule(area) | Mark::Cell { area, .. } => (&mut area.x, &mut area.y),
        };
        *x += dx;
        *y += dy;
    }

    fn bottom(&self) -> i32 {
        match self {
            Mark::Glyphs { y, .. } => *y,
            Mark::Icon { y, size, .. } => y + *size as i32,
            Mark::Bar { area, .. } | Mark::Rule(area) | Mark::Cell { area, .. } => area.y + area.h,
        }
    }
}

impl Placed {
    /// Ein Wort oder eine Reihe war breiter als das Feld.
    pub fn is_split(&self) -> bool {
        self.split
    }

    fn shift(&mut self, dx: i32, dy: i32) {
        self.marks.iter_mut().for_each(|m| m.shift(dx, dy));
        self.ink.x += dx;
        self.ink.y += dy;
        self.extent += dx;
        self.base += dy;
        if self.cap_top != i32::MAX {
            self.cap_top += dy;
        }
    }

    /// Nimmt einen fertig verschobenen Teil auf. Zeilen zählt der Aufrufer.
    fn absorb(&mut self, p: Placed) {
        let from = self.marks.len();
        self.marks.extend(p.marks);
        self.headings.extend(p.headings.into_iter().map(|r| r.start + from..r.end + from));
        self.ink = self.ink.union(p.ink);
        self.cap_top = self.cap_top.min(p.cap_top);
        self.base = self.base.max(p.base);
        self.extent = self.extent.max(p.extent);
        self.items += p.items;
        self.trimmed += p.trimmed;
        self.split |= p.split;
        self.cut |= p.cut;
        self.orphan |= p.orphan;
    }

    /// Setzt eine Zeile unter `y` und liefert das Ende der Zeile.
    fn push_line(&mut self, line: Line, x: i32, y: f32, size: u32) -> f32 {
        let tall = if line.size == 0 { size } else { line.size };
        let base = (y + 0.95 * tall as f32).round() as i32;
        let cap = base - em(tall, 0.72);
        self.cap_top = self.cap_top.min(cap);
        self.base = self.base.max(base);
        self.lines += 1;
        self.extent = self.extent.max(x + line.width);
        for part in line.parts {
            let x = x + part.x;
            self.marks.push(match part.what {
                What::Run(face, size, run) => Mark::Glyphs { x, y: base, face, size, run },
                What::Icon(icon, s) => {
                    let middle = base - em(tall, 0.36);
                    Mark::Icon { x, y: middle - s as i32 / 2, size: s, icon }
                }
                What::Cell(a, unit) => Mark::Cell { area: Area { x: x + a.x, y: base + a.y, ..a }, unit },
                What::Bar(ratio, s, w) => {
                    let area = bar_area(x, base - em(s, 0.95), w, s);
                    self.ink = self.ink.union(area);
                    Mark::Bar { area, ratio }
                }
            });
        }
        y + 1.2 * tall as f32
    }

    /// Bringt das seitliche Symbol auf die Mitte der Zeilen.
    fn align_aside(&mut self) {
        if self.cap_top == i32::MAX {
            return;
        }
        let middle = (self.cap_top + self.base) / 2;
        if let Some(Mark::Icon { y, size, .. }) = self.marks.first_mut() {
            *y = middle - *size as i32 / 2;
            self.cap_top = self.cap_top.min(*y);
            self.base = self.base.max(*y + *size as i32);
        }
    }
}
