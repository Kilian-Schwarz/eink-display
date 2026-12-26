//! Uhr im Sekundentakt. Gilt nur im laufenden Programm, gespeichert wird nichts.

use axum::extract::State;
use eink_core::SecondsWish;

use super::Ctx;
use crate::http::{blocking, ok, ApiResult, Json};

pub async fn seconds(State(ctx): State<Ctx>, Json(wish): Json<SecondsWish>) -> ApiResult {
    wish.check()?;
    set(ctx, Some(wish)).await
}

pub async fn minutes(State(ctx): State<Ctx>) -> ApiResult {
    set(ctx, None).await
}

async fn set(ctx: Ctx, wish: Option<SecondsWish>) -> ApiResult {
    let engine = ctx.app.engine.clone();
    ok(&blocking(move || engine.seconds(wish)).await??)
}
