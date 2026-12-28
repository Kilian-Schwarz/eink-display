//! Gerät > Energie: Schätzung, Verlauf, Strompreis und eigener Messwert.

use eink_core::say;
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use eink_core::energy::{calibrate, Report};
use eink_core::ports::UpkeepPort;
use serde::Deserialize;

use super::Ctx;
use crate::http::{blocking, ok, ApiError, ApiResult, Json};

fn upkeep(ctx: &Ctx) -> ApiResult<Arc<dyn UpkeepPort>> {
    ctx.app.engine.upkeep().ok_or_else(missing)
}

fn missing() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "not_managed", say!(de: "Das geht auf diesem Rahmen nicht.", en: "That doesn’t work on this frame."))
}

async fn report(port: Arc<dyn UpkeepPort>) -> ApiResult<Report> {
    blocking(move || port.energy()).await?.ok_or_else(missing)
}

pub async fn get(State(ctx): State<Ctx>) -> ApiResult {
    ok(&report(upkeep(&ctx)?).await?)
}

#[derive(Deserialize)]
pub struct Own {
    watts: f64,
    at_plug: bool,
}

/// Fehlt = bleibt, `null` = Vorgabe.
#[derive(Deserialize)]
pub struct Patch {
    #[serde(default, deserialize_with = "given")]
    price_ct: Option<Option<f64>>,
    #[serde(default)]
    plug: Option<String>,
    #[serde(default, deserialize_with = "given")]
    measured: Option<Option<Own>>,
}

fn given<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

pub async fn patch(State(ctx): State<Ctx>, Json(body): Json<Patch>) -> ApiResult {
    let port = upkeep(&ctx)?;
    let now = report(port.clone()).await?;
    let store = ctx.app.store.clone();
    let mut new = store.prefs().energy;
    if let Some(price) = body.price_ct {
        new.price_ct = price;
    }
    let plug = body.plug.map(|p| p.trim().to_string()).filter(|p| *p != new.plug);
    if let Some(plug) = &plug {
        new.plug.clone_from(plug);
    }
    if let Some(own) = body.measured {
        new.measured = match own {
            None => None,
            Some(o) => {
                let diary = blocking(move || store.diary()).await?;
                Some(calibrate(&diary, &now.model, o.watts, o.at_plug))
            }
        };
    }
    if !new.valid() {
        return Err(ApiError::invalid(say!(de: "Diese Angaben passen nicht.", en: "These details don’t work.")));
    }
    ctx.write(move |s| s.edit_prefs(|p| p.energy = new)).await?;
    if plug.is_some() {
        port.energy_changed();
    }
    ok(&report(port).await?)
}
