//! „Von unterwegs über die Zentrale“: Schalter, Adresse, Zustand.

use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use eink_core::ports::PortError;
use eink_core::{ZentralePort, ZentraleStatus};
use serde::Deserialize;
use serde_json::json;

use super::Ctx;
use crate::http::{blocking, ok, ApiError, ApiResult, Json};

const OFF_AFTER: Duration = Duration::from_secs(1);

async fn call(
    ctx: &Ctx,
    f: impl FnOnce(&dyn ZentralePort) -> Result<ZentraleStatus, PortError> + Send + 'static,
) -> ApiResult {
    let zentrale = ctx.app.zentrale.clone();
    let status = blocking(move || f(&*zentrale)).await??;
    let mut out = serde_json::to_value(&status).map_err(ApiError::internal)?;
    out["password_set"] = json!(ctx.app.store.auth_hash().is_some());
    ok(&out)
}

pub async fn get(State(ctx): State<Ctx>) -> ApiResult {
    call(&ctx, |z| z.status()).await
}

#[derive(Deserialize)]
pub struct Wanted {
    an: Option<bool>,
    server: Option<String>,
}

pub async fn patch(State(ctx): State<Ctx>, Json(body): Json<Wanted>) -> ApiResult {
    if body.an == Some(true) && ctx.app.store.auth_hash().is_none() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "password_first",
            "Lege zuerst ein Passwort für den Rahmen fest. Ohne Passwort gibt es keinen Zugriff von unterwegs.",
        ));
    }
    call(&ctx, move |z| z.set(body.an, body.server)).await
}

/// Ausschalten, auch von unterwegs. Die Antwort nimmt dann denselben Weg, den
/// sie abschaltet, darum trennt der Rahmen erst kurz danach.
pub async fn off(State(ctx): State<Ctx>) -> ApiResult {
    let zentrale = ctx.app.zentrale.clone();
    tokio::spawn(async move {
        tokio::time::sleep(OFF_AFTER).await;
        if let Ok(Err(e)) = blocking(move || zentrale.set(Some(false), None)).await {
            log::error!("Zentrale nicht ausgeschaltet: {}", e.message);
        }
    });
    ok(&json!({ "ok": true }))
}
