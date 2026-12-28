//! Dauerhafter eigener Hotspot, vergessenes Passwort und die Uhrzeit vom Handy.

use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use eink_core::ports::{HotspotConfig, HotspotTimes};
use eink_core::{say, Change, ClockRefused, ConnectError, Say};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::json;

use super::device::{call, managed};
use super::{start_session, Ctx};
use crate::auth;
use crate::guard::{AtHotspot, Remote};
use crate::http::{accepted, ok, ApiError, ApiResult, Json};

/// Älter kann die Uhr eines Handys nicht sein, das diesen Rahmen bedient.
const EARLIEST: &str = "2026-12-01T00:00:00Z";
const LATEST: &str = "2100-01-01T00:00:00Z";

pub fn valid(c: &HotspotConfig) -> Result<(), Say> {
    if c.ssid.trim().is_empty() || c.ssid.len() > 32 || c.ssid.chars().any(char::is_control) {
        return Err(say!(de: "Der Name des Hotspots braucht 1 bis 32 Zeichen, Umlaute zählen doppelt.", en: "The hotspot name needs 1 to 32 characters; accented letters count twice."));
    }
    if !(8..=63).contains(&c.password.len()) || !c.password.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        return Err(say!(de: "Das WLAN-Passwort braucht 8 bis 63 Zeichen, ohne Umlaute und Emojis.", en: "The Wi-Fi password needs 8 to 63 characters, without accented letters or emoji."));
    }
    if let HotspotTimes::Daily { from, to } = c.times {
        if from >= 1440 || to >= 1440 || from == to {
            return Err(say!(de: "Bitte wähle zwei verschiedene Uhrzeiten.", en: "Please choose two different times."));
        }
    }
    Ok(())
}

pub async fn get(State(ctx): State<Ctx>) -> ApiResult {
    managed(&ctx)?;
    let status = call(&ctx, |d| d.hotspot_status()).await?;
    let mut out = serde_json::to_value(&status).map_err(ApiError::internal)?;
    // Der letzte Rückweg ins WLAN ist gescheitert.
    let failed = call(&ctx, |d| d.setup_progress()).await.is_ok_and(|p| {
        matches!(p.problem, Some(ConnectError::Other(e)) if e == "home_unreachable")
    });
    out["home_failed"] = json!(failed);
    ok(&out)
}

pub async fn set(State(ctx): State<Ctx>, Json(body): Json<HotspotConfig>) -> ApiResult {
    managed(&ctx)?;
    valid(&body).map_err(ApiError::invalid)?;
    // Ohne Rahmen-Passwort ließe sich die Probe nie bestätigen.
    if ctx.app.store.auth_hash().is_none() {
        return Err(ApiError::invalid(say!(de: "Lege zuerst ein Passwort für den Rahmen fest.", en: "Set a password for the frame first.")));
    }
    call(&ctx, move |d| d.set_hotspot(body)).await?;
    accepted(say!(de: "Der Rahmen stellt seinen Hotspot um. Schau auf das Display.", en: "The frame is changing its hotspot. Look at the display."))
}

pub async fn show(State(ctx): State<Ctx>) -> ApiResult {
    managed(&ctx)?;
    call(&ctx, |d| d.show_hotspot()).await?;
    accepted(say!(de: "Name, Passwort und QR-Code erscheinen gleich auf dem Display.", en: "The name, password and QR code will appear on the display in a moment."))
}

pub async fn leave(State(ctx): State<Ctx>) -> ApiResult {
    managed(&ctx)?;
    call(&ctx, |d| d.leave_hotspot()).await?;
    accepted(say!(de: "Der Rahmen verbindet sich mit deinem WLAN. Schau auf das Display.", en: "The frame is connecting to your Wi-Fi. Look at the display."))
}

#[derive(Deserialize)]
pub struct Reset {
    #[serde(default)]
    code: String,
    #[serde(default)]
    password: String,
}

pub async fn reset(
    State(ctx): State<Ctx>,
    Extension(from): Extension<Remote>,
    Extension(AtHotspot(here)): Extension<AtHotspot>,
    Json(body): Json<Reset>,
) -> ApiResult {
    if !here {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "not_hotspot",
            say!(de: "Das geht nur, wenn dein Handy mit dem WLAN des Rahmens verbunden ist.", en: "This only works while your phone is connected to the frame’s Wi-Fi."),
        ));
    }
    if let Err(wait) = ctx.sessions.attempt(from, ctx.app.clock.mono()) {
        return Ok(auth::too_many(wait));
    }
    let code: String = body.code.chars().filter(|c| !c.is_whitespace()).collect();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ApiError::invalid(say!(de: "Der Code hat sechs Ziffern. Er steht auf dem Display.", en: "The code has six digits. It is on the display.")));
    }
    // Erst alles prüfen und rechnen, dann den Code verbrauchen.
    auth::check_new_password(&body.password)
        .map_err(|_| ApiError::invalid(say!(de: "Bitte wähle ein Passwort mit 8 bis 72 Zeichen.", en: "Please choose a password with 8 to 72 characters.")))?;
    if body.password.chars().count() < 8 {
        return Err(ApiError::invalid(say!(de: "Das Passwort braucht mindestens 8 Zeichen.", en: "The password needs at least 8 characters.")));
    }
    let hash = ctx.sessions.hash(body.password, ctx.app.config.bcrypt_cost).await?;
    if !ctx.sessions.code_paid(&code, ctx.app.clock.mono()) {
        let asked = code.clone();
        call(&ctx, move |d| d.take_reset_code(&asked)).await?;
        // Scheitert das Speichern, gilt derselbe Code für einen neuen Versuch.
        ctx.sessions.pay_code(&code, ctx.app.clock.mono());
    }
    if let Err(e) = ctx.write(move |s| s.set_auth_hash(&hash, false)).await {
        log::error!("Neues Passwort nicht gespeichert: {}", e.into_response().status());
        return Err(ApiError::new(
            StatusCode::INSUFFICIENT_STORAGE,
            "not_saved",
            say!(de: "Der Rahmen konnte das neue Passwort nicht speichern, das alte gilt weiter. Versuche es mit demselben Code noch einmal.", en: "The frame could not save the new password, so the old one still works. Try again with the same code."),
        ));
    }
    crate::frames::renew(&ctx).await;
    ctx.sessions.end_all();
    ctx.sessions.forgive(from);
    ctx.app.device.hotspot_used();
    log::info!("Passwort mit dem Code vom Display neu gesetzt");
    start_session(&ctx).await
}

#[derive(Deserialize)]
pub struct PhoneTime {
    now_ms: i64,
    #[serde(default)]
    zone: String,
}

pub async fn clock(State(ctx): State<Ctx>, Json(body): Json<PhoneTime>) -> ApiResult {
    let odd = || ApiError::invalid(say!(de: "Die Uhrzeit deines Handys kann nicht stimmen.", en: "The time on your phone cannot be right."));
    let time = Timestamp::from_millisecond(body.now_ms).map_err(|_| odd())?;
    let limit = |t: &str| t.parse::<Timestamp>().map_err(ApiError::internal);
    if time < limit(EARLIEST)? || time >= limit(LATEST)? {
        return Err(odd());
    }
    ctx.app.clock.set_from_phone(time).map_err(|e| match e {
        ClockRefused::Synced => ApiError::new(
            StatusCode::CONFLICT,
            "clock_set",
            say!(de: "Der Rahmen kennt die Uhrzeit schon aus dem Internet.", en: "The frame already has the time from the internet."),
        ),
        ClockRefused::Implausible => odd(),
    })?;
    // Eine gewählte Zeitzone bleibt, das Handy kann auf Reisen sein.
    let known = !body.zone.is_empty() && jiff::tz::TimeZone::get(&body.zone).is_ok();
    if known && ctx.app.store.prefs().timezone.is_empty() {
        let zone = body.zone;
        // Die Uhr steht schon; ohne Platz auf der Karte bleibt nur die Zone.
        if ctx.write(move |s| s.edit_prefs(|p| p.timezone = zone)).await.is_err() {
            log::warn!("Zeitzone vom Handy nicht gespeichert");
        }
    }
    call(&ctx, |d| {
        d.clock_changed();
        Ok(())
    })
    .await?;
    ctx.changed(Change::Settings);
    ok(&json!({ "ok": true, "time": ctx.now() }))
}
