//! Eigene Vorlagen. Private Angaben (Kalender, WLAN, Geräte, Ort) werden beim
//! Speichern immer entfernt: Beim Ausfüllen fragt die Oberfläche danach.

use eink_core::say;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use eink_core::{Canvas, Change, Design, Element, OwnTemplate, StoreError, TemplatePatch};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{share, Ctx};
use crate::http::{message, ok, ApiError, ApiResult, Json};

/// Mehr nimmt auch eine Seite als Datei nicht an.
const MAX_ELEMENTS: usize = 400;


fn gone(e: &StoreError) -> Option<ApiError> {
    match e {
        StoreError::NotFound => Some(ApiError::missing(say!(de: "Diese Vorlage gibt es nicht mehr.", en: "This template no longer exists."))),
        StoreError::Conflict => Some(ApiError::new(StatusCode::CONFLICT, "conflict", say!(de: "Diese Vorlage ist schon wieder da.", en: "This template is already back."))),
        StoreError::BadName => Some(ApiError::new(
            StatusCode::BAD_REQUEST,
            "bad_name",
            say!(de: "Gib der Vorlage einen Namen mit höchstens 80 Zeichen.", en: "Give the template a name of up to 80 characters."),
        )),
        _ => None,
    }
}

async fn run<T: Send + 'static>(
    ctx: &Ctx,
    f: impl FnOnce(&eink_core::Store) -> Result<T, StoreError> + Send + 'static,
) -> ApiResult<T> {
    ctx.write(move |s| Ok(f(s))).await?.map_err(|e| gone(&e).unwrap_or_else(|| e.into()))
}

fn card(t: &OwnTemplate) -> Value {
    json!({
        "id": t.id, "name": t.name, "about": t.about, "created_at": t.created_at,
        "updated_at": t.updated_at, "deleted_at": t.deleted_at, "element_count": t.elements.len(),
        "photo": t.elements.iter().any(|e| e.kind == "image"),
    })
}

/// Sagt einem verbundenen Rahmen Bescheid.
fn changed(ctx: &Ctx, t: OwnTemplate) -> ApiResult {
    ctx.changed(Change::Templates);
    ok(&t)
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Body {
    name: Option<String>,
    about: Option<String>,
    canvas: Option<Canvas>,
    elements: Option<Vec<Element>>,
}

/// Als Seite, damit dieselben Regeln gelten wie für Seiten in einer Datei.
pub fn as_page(t: OwnTemplate) -> Design {
    let mut page = Design::new(t.id, t.name);
    page.canvas = t.canvas;
    page.elements = t.elements;
    page
}

fn cleaned(canvas: Option<Canvas>, elements: Option<Vec<Element>>) -> ApiResult<(Canvas, Option<Vec<Element>>)> {
    let had = elements.is_some();
    let mut page = Design::new("vorlage", "Vorlage");
    page.canvas = canvas.unwrap_or_default();
    page.elements = elements.unwrap_or_default();
    if page.elements.len() > MAX_ELEMENTS {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "too_many", say!(de: "Die Seite hat zu viele Elemente für eine Vorlage.", en: "The page has too many elements for a template.")));
    }
    share::strip_private(&mut page);
    Ok((page.canvas, had.then_some(page.elements)))
}

pub async fn list(State(ctx): State<Ctx>) -> ApiResult {
    let all = run(&ctx, |s| s.templates()).await?;
    ok(&all.iter().map(card).collect::<Vec<_>>())
}

pub async fn get(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    ok(&run(&ctx, move |s| s.template(&id)).await?)
}

pub async fn create(State(ctx): State<Ctx>, Json(body): Json<Body>) -> ApiResult {
    let now = ctx.now();
    let (canvas, elements) = cleaned(body.canvas, body.elements)?;
    let (name, about) = (body.name.unwrap_or_default(), body.about.unwrap_or_default());
    changed(&ctx, run(&ctx, move |s| s.create_template(&name, &about, canvas, elements.unwrap_or_default(), now)).await?)
}

pub async fn update(State(ctx): State<Ctx>, Path(id): Path<String>, Json(body): Json<Body>) -> ApiResult {
    let now = ctx.now();
    let has_canvas = body.canvas.is_some();
    let (canvas, elements) = cleaned(body.canvas, body.elements)?;
    let patch = TemplatePatch { name: body.name, about: body.about, canvas: has_canvas.then_some(canvas), elements };
    changed(&ctx, run(&ctx, move |s| s.update_template(&id, patch, now)).await?)
}

pub async fn duplicate(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    let now = ctx.now();
    changed(&ctx, run(&ctx, move |s| s.duplicate_template(&id, now)).await?)
}

pub async fn delete(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    let now = ctx.now();
    run(&ctx, move |s| s.delete_template(&id, now)).await?;
    ctx.changed(Change::Templates);
    message(say!(de: "Die Vorlage liegt im Papierkorb.", en: "The template is in the trash."))
}

pub async fn trash(State(ctx): State<Ctx>) -> ApiResult {
    let all = run(&ctx, |s| s.gone_templates()).await?;
    ok(&all.iter().map(card).collect::<Vec<_>>())
}

pub async fn revive(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    changed(&ctx, run(&ctx, move |s| s.revive_template(&id)).await?)
}

pub async fn forget(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    run(&ctx, move |s| s.forget_template(&id)).await?;
    ctx.changed(Change::Templates);
    message(say!(de: "Endgültig gelöscht.", en: "Deleted for good."))
}
