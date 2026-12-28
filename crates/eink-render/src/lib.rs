//! Seite, Daten und Zeitpunkt zu einem fertigen Panelbild. Kein Netz, keine
//! Uhr, keine Dateien außerhalb von `MediaView`.

#![forbid(unsafe_code)]

mod arrange;
mod canvas;
mod daytime;
mod font;
mod holidays;
mod icon;
mod layout;
mod page;
mod paint;
mod photo;
#[cfg(test)]
mod probe;
mod raster;
mod screens;
mod since;
mod widgets;
mod words;

pub use page::SHOWN_LINE;
pub use widgets::MISSED_TWICE;
pub use font::{check_font, font_gaps};
#[doc(hidden)]
pub use font::{WORK_ELEMENT, WORK_PAGE};

use eink_core::{Catalog, Props, SourceKey};
pub use eink_core::{Page, RenderInput, Rendered, Screen};

/// Kann nicht scheitern, Fehler stehen in `boxes`.
///
/// `boxes` und `live` gelten für das fertige Bild, also nach dem Skalieren und
/// einer Drehung um 180 Grad. Gedrehte Elemente melden ihre ungedrehte Box, der
/// Drehpunkt ist deren linke obere Ecke.
pub fn render(input: &RenderInput<'_>) -> Rendered {
    render_counted(input).0
}

/// Für Tests: dazu die gezählte Arbeit; mehr als [`WORK_PAGE`] wird es nie.
#[doc(hidden)]
pub fn render_counted(input: &RenderInput<'_>) -> (Rendered, u64) {
    let mut fonts = font::Fonts::new(input.media);
    fonts.lang = input.lang;
    let (canvas, out) = match input.page {
        Page::Design(d) => page::design(d, input, &mut fonts),
        Page::Photo(name) => screens::photo(name, input, &mut fonts),
        Page::Builtin => screens::builtin(input, &mut fonts),
        Page::Screen(s) => (screens::screen(s, input, &mut fonts), page::Result::default()),
    };
    let (frame, areas) = canvas.finish(input.panel);
    let valid_until = out.valid_until(input.at);
    let work = out.work;
    let mut boxes = out.boxes;
    if input.panel.rotate180 {
        for b in &mut boxes {
            b.x = frame.width as i32 - b.x - b.w;
            b.y = frame.height as i32 - b.y - b.h;
        }
    }
    let r = Rendered { frame, boxes, valid_until, used: out.used, live: areas.live, data: areas.data, still: out.still, photos: out.photos, cells: areas.cells };
    (r, work)
}

/// Text, den ein Element mit diesen Eigenschaften gerade zeigt, für die Prüfung
/// im Editor. Leer, wenn nichts da ist; `None`, wenn die Art keinen Text hat.
/// `input.page` spielt keine Rolle.
pub fn widget_text(kind: &str, p: &Props, input: &RenderInput<'_>) -> Option<String> {
    widgets::plain(page::known(kind), p, &widgets::Context::new(input))
}

/// Quellen eines Elements.
pub fn keys_of(e: &eink_core::Element) -> Vec<SourceKey> {
    widgets::keys(page::kind(e), &e.properties)
}

/// Quellen, die eine Seite braucht.
pub fn sources_of(page: &Page, _cat: &dyn Catalog) -> Vec<SourceKey> {
    let (mut all, mut seen) = (Vec::new(), std::collections::HashSet::new());
    match page {
        Page::Design(d) => {
            for e in page::ordered(d) {
                for key in widgets::keys(page::kind(e), &e.properties) {
                    if seen.insert(key.clone()) {
                        all.push(key);
                    }
                }
            }
        }
        Page::Builtin => all.push(SourceKey::System),
        Page::Photo(_) | Page::Screen(_) => {}
    }
    all
}
