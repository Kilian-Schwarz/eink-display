//! Live malen. Punkte, Mengen und Reihenfolge prüfen `eink_core::malen` und die Engine.

use axum::extract::{Query, State};
use eink_core::malen::Auftrag;
use serde::Deserialize;

use super::Ctx;
use crate::http::{blocking, ok, ApiResult, Json};

#[derive(Deserialize)]
pub struct Frage {
    sitzung: Option<String>,
}

pub async fn stand(State(ctx): State<Ctx>, Query(q): Query<Frage>) -> ApiResult {
    let engine = ctx.app.engine.clone();
    ok(&blocking(move || engine.malen(None, q.sitzung.as_deref())).await??)
}

pub async fn malen(State(ctx): State<Ctx>, Json(auftrag): Json<Auftrag>) -> ApiResult {
    auftrag.check()?;
    let fertig = matches!(auftrag, Auftrag::Ende { .. });
    let engine = ctx.app.engine.clone();
    let stand = blocking(move || engine.malen(Some(auftrag), None)).await??;
    if fertig {
        ctx.changed(eink_core::Change::Photos);
    }
    ok(&stand)
}
