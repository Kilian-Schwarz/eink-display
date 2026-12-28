//! Ordner für Seiten (`pages.json`).

use eink_core::say;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use eink_core::{Change, PageFolder, Store, StoreError};
use serde::Deserialize;
use serde_json::{json, Value};

use super::Ctx;
use crate::http::{message, ok, ApiError, ApiResult, Json};

fn no_folder() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "not_found", say!(de: "Diesen Ordner gibt es nicht mehr.", en: "This folder no longer exists."))
}

fn explain(e: StoreError) -> ApiError {
    match e {
        StoreError::NotFound => no_folder(),
        StoreError::Conflict => ApiError::new(
            StatusCode::CONFLICT,
            "name_taken",
            say!(de: "Einen Ordner mit diesem Namen gibt es schon.", en: "There is already a folder with this name."),
        ),
        StoreError::TooLarge => ApiError::invalid(say!(de: "Mehr Ordner gehen nicht.", en: "No more folders are possible.")),
        other => other.into(),
    }
}

fn folder_name(name: &str) -> ApiResult<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 {
        return Err(ApiError::invalid(say!(de: "Bitte gib dem Ordner einen Namen (höchstens 60 Zeichen).", en: "Please give the folder a name (up to 60 characters).")));
    }
    Ok(name.to_string())
}

fn card(store: &Store, folder: &PageFolder) -> Value {
    let book = store.page_book();
    let count = store
        .designs()
        .iter()
        .filter(|d| book.folder_of(&d.id) == Some(folder.id.as_str()))
        .count();
    json!({ "id": folder.id, "name": folder.name, "count": count })
}

/// Ändert die Ordner abseits des Web-Fadens und meldet es (Abgleich).
async fn write<T: Send + 'static>(
    ctx: &Ctx,
    f: impl FnOnce(&Store) -> Result<T, StoreError> + Send + 'static,
) -> ApiResult<T> {
    let store = ctx.app.store.clone();
    let done = crate::http::blocking(move || f(&store)).await?.map_err(explain)?;
    // Kein eigener Grund nötig: Am Bild ändert sich nichts.
    ctx.changed(Change::Plan);
    Ok(done)
}

pub async fn list(State(ctx): State<Ctx>) -> ApiResult {
    let store = &ctx.app.store;
    let folders: Vec<Value> = store.page_book().folders.iter().map(|f| card(store, f)).collect();
    ok(&folders)
}

#[derive(Deserialize)]
pub struct Body {
    #[serde(default)]
    name: String,
    #[serde(default)]
    pages: Vec<String>,
}

pub async fn create(State(ctx): State<Ctx>, Json(body): Json<Body>) -> ApiResult {
    let name = folder_name(&body.name)?;
    let folder = write(&ctx, move |s| s.create_folder(&name, &body.pages)).await?;
    ok(&card(&ctx.app.store, &folder))
}

pub async fn rename(
    State(ctx): State<Ctx>,
    Path(id): Path<String>,
    Json(body): Json<Body>,
) -> ApiResult {
    let name = folder_name(&body.name)?;
    let folder = write(&ctx, move |s| s.rename_folder(&id, &name)).await?;
    ok(&card(&ctx.app.store, &folder))
}

pub async fn delete(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    write(&ctx, move |s| s.delete_folder(&id)).await?;
    message(say!(de: "Ordner gelöscht, die Seiten bleiben.", en: "Folder deleted, the pages stay."))
}

#[derive(Deserialize)]
pub struct Move {
    pages: Vec<String>,
    /// `null` oder fehlend: aus dem Ordner heraus.
    #[serde(default)]
    folder: Option<String>,
}

pub async fn shift(State(ctx): State<Ctx>, Json(body): Json<Move>) -> ApiResult {
    let target = body.folder.clone();
    let moved = write(&ctx, move |s| s.move_pages(&body.pages, target.as_deref())).await?;
    ok(&json!({ "moved": moved, "folder": body.folder }))
}
