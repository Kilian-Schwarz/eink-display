//! Alles rund um das Bild: Vorschau, Status, "Jetzt anzeigen".

use eink_core::say;
use eink_core::text::{speaking, Lang};
use std::time::Duration;

use axum::extract::{Extension, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use eink_core::{
    Catalog, Design, Look, Override, OverrideShow, PageRef, PanelMode, RenderReply, RenderRequest,
    Reply, Show, Target, Memories, ALBUM_ALL,
};
use serde::Deserialize;
use serde_json::json;
use tokio::time::timeout;

use super::{png, Ctx};
use crate::auth::base64;
use crate::away::Via;
use crate::guard::Remote;
use crate::http::{blocking, cached, file, lang, ok, ApiError, ApiResult, Json};

const RENDER_WAIT: Duration = Duration::from_secs(30);

/// Fragt die Engine nach einem Bild.
pub async fn ask(
    ctx: &Ctx,
    page: PageRef,
    at: Option<jiff::Timestamp>,
    mode: Option<PanelMode>,
    client_id: String,
    wait_sources: bool,
) -> ApiResult<RenderReply> {
    let (reply, receiver) = Reply::channel();
    ctx.app.engine.render(RenderRequest { page, at, mode, client_id, wait_sources }, reply);
    match timeout(RENDER_WAIT, receiver).await {
        Ok(Some(rendered)) => Ok(rendered),
        Ok(None) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "superseded",
            say!(de: "Eine neuere Vorschau hat diese überholt.", en: "A newer preview has replaced this one."),
        )),
        Err(_) => Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "busy",
            say!(de: "Der Rahmen ist gerade beschäftigt.", en: "The frame is busy right now."),
        )),
    }
}

#[derive(Deserialize)]
pub struct PreviewQuery {
    #[serde(default)]
    name: String,
}

/// `raw` ändert nichts: Das Bild besteht immer aus reinen Panelwerten.
pub async fn preview(State(ctx): State<Ctx>, Query(q): Query<PreviewQuery>) -> ApiResult {
    let page = if q.name.is_empty() {
        PageRef::PlanAt
    } else {
        let found = ctx
            .app
            .store
            .designs()
            .into_iter()
            .find(|d| d.id == q.name || d.name == q.name)
            .ok_or_else(|| ApiError::old(StatusCode::NOT_FOUND, "Design not found"))?;
        PageRef::Design(found.id)
    };
    let reply = ask(&ctx, page, None, None, format!("preview:{}", q.name), true).await?;
    Ok(file("image/png", png(&reply.frame, Look::Nominal)?))
}

pub async fn preview_live(State(ctx): State<Ctx>, Json(design): Json<Design>) -> ApiResult {
    let client = "preview_live".to_string();
    let reply = ask(&ctx, PageRef::Inline(design), None, None, client, true).await?;
    Ok(file("image/png", png(&reply.frame, Look::Panel)?))
}

#[derive(Deserialize)]
pub struct Render {
    page: PageRef,
    #[serde(default)]
    at: Option<jiff::Timestamp>,
    #[serde(default)]
    mode: Option<PanelMode>,
    client_id: String,
    #[serde(default)]
    wait_sources: bool,
}

/// Steht auf dieser Seite ein WLAN-Code? Unbekannte Seiten gelten als geheim.
fn geheim(ctx: &Ctx, id: &str) -> bool {
    ctx.app.store.design(id).map_or(true, |d| d.has_wifi_code())
}

pub async fn render(State(ctx): State<Ctx>, via: Option<Extension<Via>>, Json(body): Json<Render>) -> ApiResult {
    if body.client_id.len() > 128 {
        return Err(ApiError::invalid(say!(de: "client_id ist zu lang.", en: "client_id is too long.")));
    }
    // Vorher und nachher gefragt, falls die Seite inzwischen anders gespeichert wurde.
    let seite = match &body.page {
        PageRef::Design(id) if via.is_some() => Some(id.clone()),
        _ => None,
    };
    let vorher = seite.as_ref().is_some_and(|id| geheim(&ctx, id));
    let r = ask(&ctx, body.page, body.at, body.mode, body.client_id, body.wait_sources).await?;
    let geplant = match r.resolved.as_ref().map(|r| &r.target) {
        Some(Target::Design(id)) if via.is_some() => Some(id.clone()),
        _ => None,
    };
    let frame = r.frame;
    if vorher || [seite, geplant].iter().flatten().any(|id| geheim(&ctx, id)) {
        return ok(&json!({
            "hash": crate::zuhause::V, "width": frame.width, "height": frame.height, "mode": frame.mode,
            "png": base64(&crate::zuhause::bild()?), "boxes": [], "loading": false, "nur_zuhause": true,
        }));
    }
    let (hash, width, height, mode) = (frame.hash(), frame.width, frame.height, frame.mode);
    let encoded = base64(&png(&frame, Look::Panel)?);
    let mut out = json!({
        "hash": hash, "width": width, "height": height, "mode": mode,
        "png": encoded, "boxes": r.boxes, "loading": r.loading,
    });
    if let Some(resolved) = r.resolved {
        out["resolved"] = json!(resolved);
    }
    ok(&out)
}

/// Status der Engine, ergänzt um Namen der Seiten und Meldungen der Ablage.
pub async fn status(State(ctx): State<Ctx>, Extension(from): Extension<Remote>) -> ApiResult {
    let status = ctx.app.engine.status();
    // `Say` becomes text here already, so the language must be set.
    let mut out = speaking(lang(), || serde_json::to_value(&status)).map_err(ApiError::internal)?;
    if lang() == Lang::En {
        for source in out["sources"].as_array_mut().into_iter().flatten() {
            source["key_label"] = json!(source_in_english(source["key_label"].as_str().unwrap_or("")));
        }
    }
    let pages = [
        ("shown", status.shown.map(|s| s.page)),
        ("next", status.next.map(|n| n.page)),
    ];
    for (key, page) in pages {
        if let Some(page) = page {
            out[key]["label"] = json!(label(&ctx, &page));
        }
    }
    // Language of the display, not of the reader.
    out["language"] = json!(ctx.app.store.settings().lang().code());
    // Das WLAN zu Hause geht unterwegs niemanden etwas an.
    if from.away {
        (out["net"]["ssid"], out["net"]["ip"]) = (json!(null), json!(null));
    }
    out["problems"] = json!(ctx.app.store.problems());
    // Nur mit eigenem Hotspot, also ohne Internet.
    out["offline"] = json!(ctx.app.device.own_hotspot());
    ok(&out)
}

/// The engine names its sources in German, see `label` in eink-app/src/feeds.rs.
fn source_in_english(name: &str) -> String {
    for (de, en) in [("Wetter", "Weather"), ("Kalender", "Calendar"), ("Nachrichten", "News"), ("Daten", "Data"), ("Gerät", "Device")] {
        if let Some(rest) = name.strip_prefix(de).filter(|r| r.is_empty() || r.starts_with(' ')) {
            return format!("{en}{rest}");
        }
    }
    name.into()
}

/// Name einer Seite für Menschen.
fn label(ctx: &Ctx, page: &Target) -> String {
    let store = &ctx.app.store;
    match page {
        Target::Design(id) => store.design(id).map_or_else(|_| id.clone(), |d| d.name.clone()),
        Target::Photo(name) => store
            .images()
            .into_iter()
            .find(|m| &m.filename == name)
            .map_or_else(|| name.clone(), |m| m.original_name),
        Target::Builtin => "Datum".into(),
    }
}

fn nur_zuhause() -> ApiResult {
    let mut response = file("image/png", crate::zuhause::bild()?);
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    Ok(response)
}

pub async fn shown(State(ctx): State<Ctx>, via: Option<Extension<Via>>, headers: HeaderMap) -> ApiResult {
    let before = ctx.app.engine.shown_private();
    let frame = ctx
        .app
        .engine
        .shown()
        .ok_or_else(|| ApiError::missing(say!(de: "Der Rahmen hat noch nichts angezeigt.", en: "The frame hasn’t shown anything yet.")))?;
    // Vorher und nachher gefragt, falls das Bild gerade wechselt.
    if via.is_some() && (before || ctx.app.engine.shown_private()) {
        return nur_zuhause();
    }
    let etag = format!("\"{}\"", frame.hash());
    let bytes = png(&frame, Look::Panel)?;
    let mut response = cached(&headers, &etag, || file("image/png", bytes));
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Ok(response)
}

#[derive(Deserialize)]
pub struct ThumbsQuery {
    /// JSON-Liste der Seiten, die gerade jemand ansieht.
    #[serde(default)]
    want: String,
}

pub async fn thumbs(State(ctx): State<Ctx>, via: Option<Extension<Via>>, Query(q): Query<ThumbsQuery>) -> ApiResult {
    let want: Vec<String> = match q.want.as_str() {
        "" => Vec::new(),
        w => serde_json::from_str(w).map_err(|_| ApiError::invalid(say!(de: "want ist keine Liste.", en: "want is not a list.")))?,
    };
    let mut items = ctx.app.engine.thumbs(&want);
    if via.is_some() {
        items.retain(|page, _| !page.starts_with("version:"));
        for (_, t) in items.iter_mut().filter(|(page, _)| crate::zuhause::gesperrt(&ctx, page)) {
            *t = eink_core::Thumb { v: crate::zuhause::V.into(), fresh: true };
        }
    }
    ok(&json!({ "items": items }))
}

#[derive(Deserialize)]
pub struct ThumbQuery {
    page: String,
    #[serde(default)]
    v: String,
}

/// Mit der aktuellen Fassung `v` in der Adresse fragt der Browser nie wieder
/// nach; jede andere Adresse bekommt das neueste Bild und wird geprüft.
pub async fn thumb(
    State(ctx): State<Ctx>,
    via: Option<Extension<Via>>,
    Query(q): Query<ThumbQuery>,
    headers: HeaderMap,
) -> ApiResult {
    if via.is_some() && crate::zuhause::gesperrt(&ctx, &q.page) {
        return nur_zuhause();
    }
    let engine = ctx.app.engine.clone();
    let found = blocking(move || {
        let (v, path) = engine.thumb(&q.page)?;
        Some((v == q.v, v, std::fs::read(path).ok()?))
    })
    .await?;
    let Some((exact, v, bytes)) = found else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "pending",
            say!(de: "Diese Vorschau wird noch gezeichnet.", en: "This preview is still being drawn."),
        ));
    };
    let mut response = cached(&headers, &format!("\"{v}\""), || file("image/png", bytes));
    let keep = if exact { "private, max-age=31536000, immutable" } else { "private, no-cache" };
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(keep));
    Ok(response)
}

#[derive(Deserialize)]
pub struct FrameQuery {
    #[serde(default)]
    mode: Option<PanelMode>,
}

pub async fn frame(
    State(ctx): State<Ctx>,
    Query(q): Query<FrameQuery>,
    headers: HeaderMap,
) -> ApiResult {
    let lookup = ctx.app.lookup.clone();
    let frame = blocking(move || lookup.frame(q.mode)).await??;
    let etag = format!("\"{}\"", frame.hash);
    let live = serde_json::to_string(&frame.live).map_err(ApiError::internal)?;
    let mode = serde_json::to_value(frame.mode).map_err(ApiError::internal)?;
    let mut response =
        cached(&headers, &etag, || file("application/octet-stream", frame.bytes));
    let extra = [
        ("x-eink-mode", mode.as_str().unwrap_or_default().to_string()),
        ("x-eink-live", live),
        ("x-eink-next", frame.next_s.clamp(60, 900).to_string()),
    ];
    for (name, value) in extra {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert(name, value);
        }
    }
    Ok(response)
}

fn exists(ctx: &Ctx, show: &Show) -> bool {
    let store = &ctx.app.store;
    match show {
        Show::Design { id } => store.design(id).is_ok(),
        Show::Photo { name } => store.image_path(name).is_ok(),
        Show::Album { id } => {
            let id = if Memories::of(id).is_some() { ALBUM_ALL } else { id };
            id == ALBUM_ALL && !Catalog::album(store, id).is_empty()
                || store.photos().albums.iter().any(|a| a.id == id)
        }
        Show::Playlist { id } => store.plan().0.playlists.iter().any(|p| &p.id == id),
    }
}

pub async fn show_now(State(ctx): State<Ctx>, via: Option<Extension<Via>>, Json(ov): Json<Override>) -> ApiResult {
    if let OverrideShow::Show(show) = &ov.show {
        if !exists(&ctx, show) {
            return Err(ApiError::missing(say!(de: "Das gibt es nicht mehr.", en: "That no longer exists.")));
        }
    }
    if ov.until.is_some_and(|u| u <= ctx.now()) {
        return Err(ApiError::invalid(say!(de: "Dieser Zeitpunkt ist schon vorbei.", en: "This time has already passed.")));
    }
    if via.is_some() {
        ctx.bremse.nehmen(ctx.app.clock.mono())?;
    }
    ok(&ctx.app.engine.show_now(Some(ov)))
}

pub async fn end_show_now(State(ctx): State<Ctx>) -> ApiResult {
    ok(&ctx.app.engine.show_now(None))
}
