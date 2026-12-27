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
        Some(("design", id)) => ctx.app.store.design(id).map_or(true, |d| d.has_wifi_code()),
        Some(("photo", _)) => false,
        _ => page != "builtin",
    }
}

pub fn bild() -> ApiResult<Vec<u8>> {
    static BILD: OnceLock<Vec<u8>> = OnceLock::new();
    if let Some(b) = BILD.get() {
        return Ok(b.clone());
    }
    let page = Page::Screen(Screen::Notice {
        title: "Nur zu Hause zu sehen".into(),
        lines: vec!["Hier steht gerade etwas, das nur im WLAN des Rahmens zu sehen ist.".into()],
        qr: None,
    });
    let frame = eink_render::render(&eink_render::RenderInput {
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
    Ok(BILD.get_or_init(|| bytes).clone())
}
