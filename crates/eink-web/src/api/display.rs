//! Welches Display angeschlossen ist und die Auswahl von Hand mit Testbild.

use axum::extract::State;
use eink_core::ports::{DisplayPort, PortError};
use eink_core::{Change, PanelFound};
use serde::Deserialize;

use super::Ctx;
use crate::http::{blocking, ok, ApiResult, Json};

pub async fn get(State(ctx): State<Ctx>) -> ApiResult {
    ok(&ctx.app.display.found())
}

/// Wartet auf das Display, notfalls über eine Minute.
async fn call(
    ctx: &Ctx,
    f: impl FnOnce(&dyn DisplayPort) -> Result<PanelFound, PortError> + Send + 'static,
) -> ApiResult {
    let display = ctx.app.display.clone();
    ok(&blocking(move || f(&*display)).await??)
}

pub async fn detect(State(ctx): State<Ctx>) -> ApiResult {
    call(&ctx, |d| d.detect()).await
}

#[derive(Deserialize)]
pub struct Choice {
    display_type: String,
}

pub async fn choose(State(ctx): State<Ctx>, Json(body): Json<Choice>) -> ApiResult {
    call(&ctx, move |d| d.choose(&body.display_type)).await
}

#[derive(Deserialize)]
pub struct Seen {
    ok: bool,
}

pub async fn confirm(State(ctx): State<Ctx>, Json(body): Json<Seen>) -> ApiResult {
    let answer = call(&ctx, move |d| d.confirm(body.ok)).await?;
    ctx.changed(Change::Settings);
    Ok(answer)
}
