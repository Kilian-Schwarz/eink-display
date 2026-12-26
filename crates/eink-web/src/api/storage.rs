//! Gerät > Speicher.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use eink_core::ports::UpkeepPort;
use serde::Deserialize;
use serde_json::json;

use super::Ctx;
use crate::http::{accepted, blocking, message, ok, ApiError, ApiResult, Json};

pub async fn get(State(ctx): State<Ctx>) -> ApiResult {
    let storage = ctx.write(|s| s.storage()).await?;
    let mut out = json!(storage);
    out["optimize"] = json!(ctx.app.engine.upkeep().map(|u| u.optimize_state()));
    ok(&out)
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Cache,
    BeforeRestore,
}

#[derive(Deserialize)]
pub struct Clear {
    what: What,
}

pub async fn clear(State(ctx): State<Ctx>, Json(body): Json<Clear>) -> ApiResult {
    let store = ctx.app.store.clone();
    blocking(move || match body.what {
        What::Cache => store.clear_cache(),
        What::BeforeRestore => store.drop_before_restore(),
    })
    .await?
    .map_err(ApiError::internal)?;
    message("Der Platz ist wieder frei.")
}

#[derive(Deserialize)]
pub struct Optimize {
    #[serde(default)]
    apply: bool,
    /// Beim Ersetzen: Es gibt eine Sicherung.
    #[serde(default)]
    backed_up: bool,
}

fn upkeep(ctx: &Ctx) -> ApiResult<Arc<dyn UpkeepPort>> {
    ctx.app.engine.upkeep().ok_or_else(|| {
        ApiError::new(StatusCode::CONFLICT, "not_managed", "Das geht auf diesem Rahmen nicht.")
    })
}

pub async fn optimize(State(ctx): State<Ctx>, Json(body): Json<Optimize>) -> ApiResult {
    if body.apply && !body.backed_up {
        return Err(ApiError::invalid("Lade vorher eine Sicherung herunter."));
    }
    if !upkeep(&ctx)?.optimize(body.apply) {
        return Err(ApiError::new(StatusCode::CONFLICT, "busy", "Die Fotos werden gerade schon geprüft."));
    }
    accepted("Die Fotos werden geprüft.")
}

pub async fn optimize_stop(State(ctx): State<Ctx>) -> ApiResult {
    upkeep(&ctx)?.optimize_stop();
    message("Angehalten.")
}

pub async fn diary(State(ctx): State<Ctx>) -> ApiResult {
    ok(&ctx.write(|s| Ok(s.diary())).await?)
}
