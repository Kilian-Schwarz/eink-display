//! Was unterwegs an die Stelle eines Bilds tritt, das nur zu Hause zu sehen
//! ist: Seiten mit WLAN-Code, Kopplungscode, Hotspot und Passwort.

use std::sync::{Arc, OnceLock};

use eink_core::{Decoded, Fetched, Look, MediaView, Page, PanelMode, PanelProfile, PhotoExtra, PhotoKey, Screen, SourceKey, SourceView};

use crate::api::{png, Ctx};
use crate::http::ApiResult;

/// Fassung in `/api/thumbs`. Ändert sich die Seite, kommt wieder eine echte.
pub const V: &str = "zuhause";

struct Nichts;

impl SourceView for Nichts {
    fn get(&self, _: &SourceKey) -> Option<Arc<Fetched>> {
        None
    }
}

impl MediaView for Nichts {
    fn image(&self, _: &str) -> Option<Arc<Decoded>> {
        None
    }
    fn photo(&self, _: &str) -> PhotoExtra {
        PhotoExtra::default()
    }
    fn font(&self, _: &str) -> Option<Arc<Vec<u8>>> {
        None
    }
    fn album(&self, _: &str) -> Vec<PhotoKey> {
        Vec::new()
    }
}

/// Ob eine Vorschau (`Engine::thumbs`) unterwegs gesperrt ist. Frühere
/// Fassungen gibt es dort nie, Unbekanntes auch nicht.
pub fn gesperrt(ctx: &Ctx, page: &str) -> bool {
    match page.split_once(':') {
        // Die Miniatur kann älter sein als die Seite, auch über einen Neustart.
        Some(("design", id)) => ctx.app.store.design(id).map_or(true, |d| d.has_wifi_code()) || hatte_code(ctx, id),
        Some(("photo", _)) => false,
        _ => page != "builtin",
    }
}

/// Zeigte eine aufbewahrte Fassung den Zugang zum WLAN? Unlesbares zählt als ja.
fn hatte_code(ctx: &Ctx, id: &str) -> bool {
    let store = &ctx.app.store;
    let erste = store.history_page(id, None, 1);
    let stand = format!("{} {}", erste.total, erste.items.first().map_or("", |h| h.timestamp.as_str()));
    if let Some((s, ja)) = crate::auth::lock(&ctx.hatte_code).get(id) {
        if *s == stand {
            return *ja;
        }
    }
    let alle = store.history_page(id, None, usize::MAX).items;
    let ja = alle.iter().any(|h| store.snapshot(id, &h.timestamp).map_or(true, |s| s.design.has_wifi_code()));
    crate::auth::lock(&ctx.hatte_code).insert(id.into(), (stand, ja));
    ja
}

pub fn bild() -> ApiResult<Vec<u8>> {
    static BILDER: [OnceLock<Vec<u8>>; 2] = [const { OnceLock::new() }; 2];
    let lang = crate::http::lang();
    let bild = &BILDER[lang as usize];
    if let Some(b) = bild.get() {
        return Ok(b.clone());
    }
    let page = Page::Screen(Screen::Notice {
        title: eink_core::say!(de: "Nur zu Hause zu sehen", en: "Only visible at home"),
        lines: vec![eink_core::say!(
            de: "Hier steht gerade etwas, das nur im WLAN des Rahmens zu sehen ist.",
            en: "The frame is showing something that can only be seen on its Wi-Fi."
        )],
        qr: None,
    });
    let frame = eink_render::render(&eink_render::RenderInput {
        lang,
        page: &page,
        at: &jiff::Zoned::default(),
        clock_ok: false,
        quiet: false,
        seconds: None,
        panel: &PanelProfile::new(PanelMode::Mono),
        sources: &Nichts,
        media: &Nichts,
    })
    .frame;
    let bytes = png(&frame, Look::Panel)?;
    Ok(bild.get_or_init(|| bytes).clone())
}
