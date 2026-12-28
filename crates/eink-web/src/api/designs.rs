use eink_core::say;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use eink_core::{Canvas, Change, Design, DesignPatch, Element, Show, Store, StoreError};
use serde::Deserialize;
use serde_json::{json, Value};

use super::Ctx;
use crate::http::{blocking, lang, message, ok, ApiError, ApiResult, Json};

fn missing(e: StoreError, what: &str) -> ApiError {
    match e {
        StoreError::NotFound => ApiError::old(StatusCode::NOT_FOUND, what),
        other => other.into(),
    }
}

fn not_found(e: StoreError) -> ApiError {
    missing(e, "Design not found")
}

fn name_required() -> ApiError {
    ApiError::old(StatusCode::BAD_REQUEST, "Name is required")
}

pub async fn list(State(ctx): State<Ctx>, via: Option<axum::Extension<crate::away::Via>>) -> ApiResult {
    let book = ctx.app.store.page_book();
    let designs: Vec<Value> = ctx
        .app
        .store
        .designs()
        .into_iter()
        .map(|d| {
            let folder = book.folder_of(&d.id);
            let mut card = json!(d);
            card["folder"] = json!(folder);
            // Damit die Liste unterwegs sagt, was sich dort nicht öffnen lässt.
            if via.is_some() && ctx.app.store.design(&d.id).map_or(true, |d| d.has_wifi_code()) {
                card["nur_zuhause"] = json!(true);
            }
            card
        })
        .collect();
    ok(&json!({ "designs": designs }))
}

#[derive(Default, Deserialize)]
pub struct Body {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    elements: Option<Vec<Element>>,
    #[serde(default)]
    canvas: Option<Canvas>,
    #[serde(default)]
    keep_alive: Option<bool>,
    /// Nur beim Anlegen: gleich in diesen Ordner.
    #[serde(default)]
    folder: Option<String>,
}

pub async fn create(State(ctx): State<Ctx>, Json(body): Json<Body>) -> ApiResult {
    let name = body.name.filter(|n| !n.trim().is_empty()).ok_or_else(name_required)?;
    let now = ctx.now();
    let design = ctx
        .write(move |s| {
            let design = s.create_design(
                &name,
                body.elements.unwrap_or_default(),
                body.canvas.unwrap_or_default(),
                now,
            )?;
            // Ein inzwischen gelöschter Ordner darf die neue Seite nicht kosten.
            if let Some(folder) = body.folder {
                match s.move_pages(std::slice::from_ref(&design.id), Some(&folder)) {
                    Err(StoreError::NotFound) => {}
                    other => drop(other?),
                }
            }
            Ok(design)
        })
        .await?;
    ctx.changed(Change::Design(design.id.clone()));
    ok(&design)
}

pub async fn active(State(ctx): State<Ctx>) -> ApiResult {
    let store = &ctx.app.store;
    let id = store
        .active_id()
        .ok_or_else(|| ApiError::old(StatusCode::NOT_FOUND, "No active design"))?;
    ok(&*store.design(&id).map_err(|e| missing(e, "No active design"))?)
}

pub async fn get(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    ok(&*ctx.app.store.design(&id).map_err(not_found)?)
}

async fn save(ctx: &Ctx, id: String, patch: DesignPatch) -> ApiResult {
    ctx.app.store.design(&id).map_err(not_found)?;
    let now = ctx.now();
    let design: Design = ctx.write(move |s| s.update_design(&id, patch, now)).await?;
    ctx.changed(Change::Design(design.id.clone()));
    ok(&design)
}

pub async fn update(
    State(ctx): State<Ctx>,
    Path(id): Path<String>,
    Json(body): Json<Body>,
) -> ApiResult {
    let patch = DesignPatch {
        name: body.name.filter(|n| !n.trim().is_empty()),
        elements: body.elements,
        canvas: body.canvas,
        keep_alive: body.keep_alive,
    };
    save(&ctx, id, patch).await
}

pub async fn rename(
    State(ctx): State<Ctx>,
    Path(id): Path<String>,
    Json(body): Json<Body>,
) -> ApiResult {
    let name = body.name.filter(|n| !n.trim().is_empty()).ok_or_else(name_required)?;
    save(&ctx, id, DesignPatch { name: Some(name), ..Default::default() }).await
}

#[derive(Deserialize)]
pub struct Force {
    #[serde(default)]
    force: bool,
}

pub async fn delete(
    State(ctx): State<Ctx>,
    Path(id): Path<String>,
    Query(q): Query<Force>,
) -> ApiResult {
    ctx.app.store.design(&id).map_err(not_found)?;
    if !q.force {
        let used = used_by(&ctx.app.store, &Show::Design { id: id.clone() });
        if let Some(name) = used.first().and_then(|u| u["name"].as_str()) {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "in_use",
                say!(de: "Diese Seite ist eingeplant: „{name}“.", en: "This page is in the schedule: “{name}”."),
            )
            .with("used_by", &used));
        }
    }
    // Sie liegt danach im Papierkorb und behält dort ihren Ordner.
    let gone = id.clone();
    ctx.write(move |s| s.delete_design(&gone)).await?;
    ctx.changed(Change::Design(id));
    message("Design deleted")
}

/// Stellen im Plan, die `what` zeigen.
pub fn used_by(store: &Store, what: &Show) -> Vec<Value> {
    let (plan, _) = store.plan();
    let mut used: Vec<Value> = plan
        .entries
        .iter()
        .filter(|e| e.show == *what)
        .map(|e| json!({ "type": "entry", "id": e.id, "name": e.name }))
        .collect();
    used.extend(
        plan.playlists
            .iter()
            .filter(|p| p.items.contains(what))
            .map(|p| json!({ "type": "playlist", "id": p.id, "name": p.name })),
    );
    if plan.default.as_ref() == Some(what) {
        used.push(json!({ "type": "default", "id": "default", "name": say!(de: "Standard", en: "Default page").get(lang()) }));
    }
    used
}

pub async fn activate(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    ctx.app.store.design(&id).map_err(not_found)?;
    let target = id.clone();
    ctx.write(move |s| s.activate(&target)).await?;
    ctx.changed(Change::Design(id));
    message("Design activated")
}

pub async fn duplicate(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    let source = ctx.app.store.design(&id).map_err(not_found)?;
    let now = ctx.now();
    let copy = ctx
        .write(move |s| {
            let copy_of = say!(de: "Kopie von {}", en: "Copy of {}"; source.name);
            let name = copy_of.get(eink_core::text::spoken()).to_string();
            let copy = s.duplicate_design(&source.id, &name, now)?;
            // Die Kopie liegt neben dem Original.
            if let Some(folder) = s.page_book().folder_of(&source.id) {
                s.move_pages(std::slice::from_ref(&copy.id), Some(folder))?;
            }
            Ok(copy)
        })
        .await?;
    ctx.changed(Change::Design(copy.id.clone()));
    ok(&copy)
}

#[derive(Deserialize)]
pub struct Part {
    pub before: Option<String>,
    pub limit: Option<usize>,
}

/// Ohne `limit` wie in der Go-Version eine Liste (die neuesten 200), mit
/// `limit` stückweise: `{items, next, total, damaged}`.
pub async fn history(
    State(ctx): State<Ctx>,
    Path(id): Path<String>,
    Query(q): Query<Part>,
) -> ApiResult {
    let Some(limit) = q.limit else {
        return ok(&ctx.write(move |s| Ok(s.history(&id))).await?);
    };
    let limit = limit.clamp(1, 200);
    ok(&ctx.write(move |s| Ok(s.history_page(&id, q.before.as_deref(), limit))).await?)
}

fn not_in_trash(e: StoreError) -> ApiError {
    let (status, code, text) = match e {
        StoreError::NotFound => (StatusCode::NOT_FOUND, "not_found", say!(de: "Diese Seite liegt nicht mehr im Papierkorb.", en: "This page is no longer in the trash.")),
        StoreError::Conflict => (StatusCode::CONFLICT, "conflict", say!(de: "Diese Seite ist schon wieder da.", en: "This page is already back.")),
        other => return other.into(),
    };
    ApiError::new(status, code, text)
}

/// Gelöschte Seiten, deren Fassungen noch da sind.
pub async fn gone(State(ctx): State<Ctx>, via: Option<axum::Extension<crate::away::Via>>) -> ApiResult {
    let fern = via.is_some();
    let liste = ctx.write(move |s| {
        let zeile = |g: eink_core::GonePage| {
            let zu = fern && s.snapshot(&g.id, &g.last).map_or(true, |f| f.design.has_wifi_code());
            let mut v = json!(g);
            if zu {
                v["nur_zuhause"] = json!(true);
            }
            v
        };
        Ok(s.gone_designs().into_iter().map(zeile).collect::<Vec<Value>>())
    });
    ok(&liste.await?)
}

pub async fn revive(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    let now = ctx.now();
    let store = ctx.app.store.clone();
    let design =
        blocking(move || store.revive_design(&id, now)).await?.map_err(not_in_trash)?;
    ctx.changed(Change::Design(design.id.clone()));
    ok(&design)
}

/// Löscht eine schon gelöschte Seite samt aller Fassungen endgültig.
pub async fn forget(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    let store = ctx.app.store.clone();
    blocking(move || {
        store.forget_design(&id)?;
        store.forget_page(&id)
    })
    .await?
    .map_err(not_in_trash)?;
    message(say!(de: "Endgültig gelöscht.", en: "Deleted for good."))
}

/// Zeitstempel werden zu Dateinamen: nur, was wie einer aussieht.
pub fn stamp(ts: String) -> ApiResult<String> {
    let fine = ts.len() <= 64 && ts.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
    if fine && !ts.is_empty() {
        Ok(ts)
    } else {
        Err(ApiError::old(StatusCode::NOT_FOUND, "Snapshot not found"))
    }
}

pub async fn snapshot(State(ctx): State<Ctx>, Path((id, ts)): Path<(String, String)>) -> ApiResult {
    let ts = stamp(ts)?;
    let store = ctx.app.store.clone();
    let found = blocking(move || store.snapshot(&id, &ts)).await?;
    ok(&found.map_err(|e| missing(e, "Snapshot not found"))?)
}

pub async fn restore(State(ctx): State<Ctx>, Path((id, ts)): Path<(String, String)>) -> ApiResult {
    let ts = stamp(ts)?;
    ctx.app.store.snapshot(&id, &ts).map_err(|e| missing(e, "Snapshot not found"))?;
    let now = ctx.now();
    let design = ctx.write(move |s| s.restore(&id, &ts, now)).await?;
    ctx.changed(Change::Design(design.id.clone()));
    ok(&design)
}
