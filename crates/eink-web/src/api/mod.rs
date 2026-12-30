//! Routen und Anmeldung; die übrigen Endpunkte liegen in den Untermodulen.

mod clock;
mod designs;
mod device;
mod display;
mod energy;
mod hotspot;
mod malen;
mod media;
pub(crate) mod neighbours;
mod pages;
mod photos;
mod plan;
mod remote;
mod screen;
mod settings;
mod storage;
mod templates;
pub(crate) mod share;
mod leben;
mod leitung;
mod zentrale;

use eink_core::say;
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Extension, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::Router;
use eink_core::{Change, Frame, Look, PanelMode, StoreError};
use eink_tunnel::sprache::Lang;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::{watch, Semaphore};

use crate::auth::{self, Sessions};
use crate::guard::{self, AtHotspot, OnHotspot, Remote};
use crate::http::{blocking, file, ok, ApiError, ApiResult, Json};
use crate::{assets, AppState};

pub struct Inner {
    pub app: AppState,
    pub sessions: Sessions,
    /// Personen und Sitzungen von unterwegs.
    pub gaeste: crate::gaeste::Gaeste,
    /// Offener Einrichtungslink.
    pub tuer: crate::tuer::Tuer,
    /// „Jetzt zeigen“ von unterwegs.
    pub bremse: crate::away::Bremse,
    pub takt: crate::away::Takt,
    pub marken: crate::marken::Marken,
    /// Je Seite: Stand ihrer Fassungen und ob eine davon einen WLAN-Code hatte.
    pub hatte_code: std::sync::Mutex<std::collections::HashMap<String, (String, bool)>>,
    /// Weckt wartende `GET /api/refresh_status`.
    pub trigger: watch::Sender<u64>,
    /// Bilder, die gerade im Speicher gepuffert werden.
    pub uploads: Semaphore,
    /// Davon wird nur eines zugleich dekodiert.
    pub decoding: Semaphore,
    /// Bremse für andere Rahmen.
    pub gate: crate::frames::Gate,
    /// Verbindungen aus dem eigenen Netz, ausgehandelt über den Server.
    pub direkt: Option<eink_direkt::Direkt>,
}

pub type Ctx = Arc<Inner>;

/// Language of the frame, setting `language`.
fn display_lang(ctx: &Ctx) -> Lang {
    ctx.app.store.settings().lang()
}

pub fn router(app: AppState) -> Router {
    let config = app.config.clone();
    auth::bootstrap_password(&app.store, &config.admin_password, config.bcrypt_cost);
    settings::bootstrap_hass(&app.store, &config.hass_url, &config.hass_token);

    let ctx: Ctx = Arc::new(Inner {
        sessions: Sessions::new(app.store.clone()),
        gaeste: crate::gaeste::Gaeste::new(app.store.dir()),
        tuer: crate::tuer::Tuer::new(),
        app,
        bremse: crate::away::Bremse::default(),
        takt: crate::away::Takt::default(),
        marken: crate::marken::Marken::new(),
        hatte_code: Default::default(),
        trigger: watch::Sender::new(0),
        uploads: Semaphore::new(2),
        decoding: Semaphore::new(1),
        gate: crate::frames::Gate::new(),
        direkt: config.direkt.then(leitung::direkt_neu),
    });
    Router::new()
        .route("/", get(root))
        .route("/setup", get(setup_page))
        .route("/designer", get(|State(ctx): State<Ctx>, h: HeaderMap| async move { assets::start(&h, "index", display_lang(&ctx)) }))
        .route(
            "/media",
            get(|| async { (StatusCode::FOUND, [(header::LOCATION, "/designer#fotos")]) }),
        )
        .route("/login", get(|h: HeaderMap| async move { assets::start(&h, "login", Lang::De) }))
        // Nur die leere Seite; wer da ist, erfährt sie über /api/neighbours.
        .route("/frames", get(|h: HeaderMap| async move { assets::start(&h, "frames", Lang::De) }))
        .route("/static/{*path}", get(assets::static_file))
        .route("/favicon.ico", get(favicon))
        .route("/health", get(health))
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/setup", post(setup))
        .route("/api/auth/reset", post(hotspot::reset))
        .route("/api/clock", post(hotspot::clock))
        .route("/api/auth/status", get(status))
        .route("/api/auth/password", post(password))
        .route("/api/neighbours", get(neighbours::get))
        .route("/api/designs", get(designs::list).post(designs::create))
        .route("/api/designs/active", get(designs::active))
        .route("/api/gone-designs", get(designs::gone))
        .route("/api/gone-designs/{id}", delete(designs::forget))
        .route("/api/gone-designs/{id}/restore", post(designs::revive))
        .route("/api/templates", get(templates::list).post(templates::create))
        .route("/api/templates/{id}", get(templates::get).patch(templates::update).delete(templates::delete))
        .route("/api/templates/{id}/duplicate", post(templates::duplicate))
        .route("/api/gone-templates", get(templates::trash))
        .route("/api/gone-templates/{id}", delete(templates::forget))
        .route("/api/gone-templates/{id}/restore", post(templates::revive))
        .route("/api/page-folders", get(pages::list).post(pages::create))
        .route("/api/page-folders/move", post(pages::shift))
        .route("/api/page-folders/{id}", patch(pages::rename).delete(pages::delete))
        .route(
            "/api/designs/{id}",
            get(designs::get).put(designs::update).patch(designs::rename).delete(designs::delete),
        )
        .route("/api/designs/{id}/activate", post(designs::activate))
        .route("/api/designs/{id}/duplicate", post(designs::duplicate))
        .route("/api/designs/{id}/file", get(share::download))
        .route("/api/designs/{id}/file/info", get(share::info))
        .route("/api/page-file/check", post(share::inspect))
        .route("/api/page-file/import", post(share::import))
        .route("/api/designs/{id}/history", get(designs::history))
        .route("/api/designs/{id}/history/{ts}", get(designs::snapshot))
        .route("/api/designs/{id}/history/{ts}/restore", post(designs::restore))
        .route("/api/media/images", get(media::images))
        .route("/api/media/images/thumb/{f}", get(media::thumb))
        .route("/api/media/images/upload", post(media::upload_image))
        .route("/api/media/images/{f}", delete(media::delete_image))
        .route("/api/media/fonts", get(media::fonts))
        .route("/api/media/fonts/upload", post(media::upload_font))
        .route("/api/media/fonts/{f}", delete(media::delete_font))
        .route("/image/{f}", get(media::image))
        .route("/font/{f}", get(media::font))
        .route("/location_search", get(settings::location_search))
        .route("/preview", get(screen::preview))
        .route("/api/preview_live", post(screen::preview_live))
        .route("/api/render", post(screen::render))
        .route("/api/status", get(screen::status))
        .route("/api/shown.png", get(screen::shown))
        .route("/api/thumbs", get(screen::thumbs))
        .route("/api/thumbs/image", get(screen::thumb))
        .route("/api/frame", get(screen::frame))
        .route("/api/malen", get(malen::stand).post(malen::malen).layer(axum::extract::DefaultBodyLimit::max(32 << 10)))
        .route("/api/clock/seconds", post(clock::seconds).delete(clock::minutes))
        .route("/api/show_now", post(screen::show_now).delete(screen::end_show_now))
        .route("/api/widget_content", post(settings::widget_content))
        .route("/api/pickups", post(media::read_pickups))
        .route("/api/widget_layouts/{type}", get(settings::widget_layouts))
        .route("/settings", get(settings::settings))
        .route("/update_settings", post(settings::update_settings))
        .route("/display_profiles", get(settings::display_profiles))
        .route("/api/trigger_refresh", post(settings::trigger_refresh))
        .route("/api/refresh_status", get(settings::refresh_status))
        .route("/api/client_heartbeat", post(settings::client_heartbeat))
        .route("/api/hass/config", get(settings::hass).post(settings::set_hass))
        .route("/api/hass/entities", get(settings::hass_entities))
        .route("/api/prefs", get(settings::prefs).patch(settings::patch_prefs))
        .route("/api/plan", get(plan::get).put(plan::put))
        .route("/api/plan/timeline", get(plan::timeline))
        .route("/api/plan/history", get(plan::history))
        .route("/api/plan/history/{ts}", get(plan::version))
        .route("/api/photos", get(photos::list).post(photos::upload))
        .route("/api/photos/bulk", post(photos::bulk))
        .route("/api/photos/bundled", post(photos::add_bundled))
        .route("/api/photos/{f}", patch(photos::change))
        .route("/api/photos/{f}/panel.png", get(photos::panel))
        .route("/api/trash", get(photos::trash).delete(photos::empty_trash))
        .route("/api/trash/erase", post(photos::erase))
        .route("/api/trash/{f}/restore", post(photos::restore))
        .route("/api/photos/{f}/history", get(photos::history))
        .route("/api/albums", get(photos::albums).post(photos::create_album))
        .route("/api/albums/{id}", patch(photos::change_album).delete(photos::delete_album))
        .route("/api/panel", get(display::get))
        .route("/api/panel/detect", post(display::detect))
        .route("/api/panel/choose", post(display::choose))
        .route("/api/panel/confirm", post(display::confirm))
        .route("/api/setup/status", get(device::setup_status))
        .route("/api/setup/state", get(device::setup_state))
        .route("/api/setup/finish", post(device::setup_finish))
        .route("/api/setup/rescan", post(device::setup_rescan))
        .route("/api/device/wifi", get(device::wifi))
        .route("/api/device/wifi/change", post(device::wifi_change))
        .route("/api/device/hotspot", get(hotspot::get).post(hotspot::set))
        .route("/api/device/hotspot/show", post(hotspot::show))
        .route("/api/device/hotspot/leave", post(hotspot::leave))
        .route("/api/device/update", get(device::update))
        .route("/api/device/update/check", post(device::update_check))
        .route("/api/device/update/install", post(device::update_install))
        .route("/api/device/backup", get(device::backup))
        .route("/api/device/restore", post(device::restore))
        .route("/api/device/energy", get(energy::get).patch(energy::patch))
        .route("/api/device/storage", get(storage::get))
        .route("/api/device/storage/clear", post(storage::clear))
        .route("/api/device/storage/optimize", post(storage::optimize).delete(storage::optimize_stop))
        .route("/api/device/diary", get(storage::diary))
        .route("/api/remote", get(remote::get))
        .route("/api/remote/connect", post(remote::connect))
        .route("/api/remote/disconnect", post(remote::disconnect))
        .route("/api/remote/remove", post(remote::remove))
        .route("/api/remote/qr/{what}", get(remote::qr))
        .route("/api/zentrale", get(zentrale::get).patch(zentrale::patch))
        .route("/api/zentrale/einrichten", post(zentrale::einrichten).delete(zentrale::abbrechen))
        .route("/api/zentrale/diagnose", get(zentrale::diagnose))
        .route("/api/zentrale/personen/{id}", delete(zentrale::person_entfernen))
        .route("/api/zentrale/personen/{id}/rolle", post(zentrale::person_rolle))
        .route("/api/zentrale/personen/{id}/gesehen", post(zentrale::person_gesehen))
        .route("/api/zentrale/geraete/{id}", delete(zentrale::geraet_entfernen))
        .route("/api/leben", get(leben::get))
        .route("/api/leben/neu", post(leben::getauscht).delete(leben::zurueck))
        .route("/leitung/leben", post(leben::vom_server))
        .route("/leitung/stand", get(leitung::stand))
        .route("/leitung/vorstellen", post(leitung::vorstellen))
        .route("/leitung/anmelden", post(leitung::anmelden))
        .route("/leitung/passkeys", post(leitung::passkeys))
        .route("/leitung/entfernen", post(leitung::entfernen))
        .route("/leitung/rolle", post(leitung::rolle))
        .route("/leitung/abmelden", post(leitung::abmelden))
        .route("/leitung/abschied", post(leitung::abschied))
        .route("/leitung/einladung", post(leitung::einladen))
        .route("/leitung/einladung/{nr}", delete(leitung::ausladen))
        .route("/leitung/diagnose", get(leitung::diagnose))
        .route("/leitung/ausweis", post(leitung::ausweis))
        .route("/leitung/finden", post(leitung::finden))
        .route("/leitung/anschluss", post(leitung::anschluss))
        .route("/leitung/direkt", post(leitung::direkt))
        .route("/leitung/direkt/{id}/weiter", post(leitung::direkt_weiter))
        .route("/api/device/restart", post(device::restart))
        .route("/api/device/power_off", post(device::power_off))
        .route("/api/device/reset", post(device::reset))
        .merge(crate::frames::routes())
        .fallback(|| async { ApiError::old(StatusCode::NOT_FOUND, "not found") })
        // Jeder Endpunkt mit Upload zählt seine Bytes selbst (`http.rs`).
        .layer(DefaultBodyLimit::disable())
        .layer(axum::middleware::from_fn_with_state(ctx.clone(), guard::guard))
        .layer(axum::middleware::from_fn_with_state(ctx.clone(), |State(ctx): State<Ctx>, request, next| async move {
            crate::http::speak(display_lang(&ctx), request, next).await
        }))
        .with_state(ctx)
}

impl Inner {
    pub fn now(&self) -> jiff::Timestamp {
        self.app.clock.now()
    }

    /// Jetzt in der Zeitzone des Rahmens (Vertrag 4.1).
    pub fn local_now(&self) -> jiff::Zoned {
        self.now().to_zoned(self.time_zone())
    }

    pub fn time_zone(&self) -> jiff::tz::TimeZone {
        [self.app.store.prefs().timezone, std::env::var("TZ").unwrap_or_default()]
            .iter()
            .filter(|n| !n.is_empty())
            .find_map(|n| jiff::tz::TimeZone::get(n).ok())
            .or_else(|| jiff::tz::TimeZone::get("Europe/Berlin").ok())
            .unwrap_or(jiff::tz::TimeZone::UTC)
    }

    pub fn changed(&self, what: Change) {
        self.app.engine.changed(what);
    }

    /// Ändern der Ablage abseits des Web-Fadens, weil es auf die Karte wartet.
    pub async fn write<T: Send + 'static>(
        self: &Arc<Self>,
        f: impl FnOnce(&eink_core::Store) -> Result<T, StoreError> + Send + 'static,
    ) -> ApiResult<T> {
        let store = self.app.store.clone();
        Ok(blocking(move || f(&store)).await??)
    }

    /// Ändert die Vorlieben ausgehend vom Stand unter der Schreibsperre. Lehnt
    /// `f` ab, bleibt alles, wie es ist.
    pub async fn edit_prefs(
        self: &Arc<Self>,
        f: impl FnOnce(&mut eink_core::Prefs) -> ApiResult<()> + Send + 'static,
    ) -> ApiResult<eink_core::Prefs> {
        self.write(move |s| s.try_edit_prefs(f)).await?
    }
}

pub fn png(frame: &Frame, look: Look) -> ApiResult<Vec<u8>> {
    let pixels = frame.width as usize * frame.height as usize;
    if pixels == 0 || frame.pixels.len() != pixels {
        return Err(ApiError::internal("frame has the wrong size"));
    }
    Ok(frame.to_png(look))
}

async fn root(State(ctx): State<Ctx>, Extension(on): Extension<OnHotspot>, Extension(here): Extension<AtHotspot>, headers: HeaderMap) -> Response {
    guard::root_page(&ctx, on, here, &headers).await
}

async fn setup_page(State(ctx): State<Ctx>, headers: HeaderMap) -> ApiResult {
    if ctx.app.device.own_hotspot() {
        return Ok((StatusCode::FOUND, [(header::LOCATION, "/designer")]).into_response());
    }
    assets::page(&headers, "setup/index.html")
}

async fn favicon(headers: HeaderMap) -> Response {
    if let Some(a) = assets::find("favicon.png").or_else(|| assets::find("css/favicon.png")) {
        return assets::serve(&headers, a);
    }
    // Kleiner Bilderrahmen: schwarzer Rand, weiße Fläche.
    let mut icon = Frame::filled(32, 32, PanelMode::Mono, 0);
    for (i, p) in icon.pixels.iter_mut().enumerate() {
        let (x, y) = (i % 32, i / 32);
        *p = u8::from((5..27).contains(&x) && (7..25).contains(&y));
    }
    let mut response = file("image/png", icon.to_png(Look::Nominal));
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, header::HeaderValue::from_static("public, max-age=604800"));
    response
}

async fn health(State(ctx): State<Ctx>) -> ApiResult {
    ok(&json!({ "status": "ok", "version": ctx.app.config.version }))
}

#[derive(Deserialize)]
struct Password {
    #[serde(default)]
    password: String,
    /// For the display, only read by [`setup`].
    #[serde(default)]
    language: String,
    /// Statt `password`: das Geheimnis aus dem QR-Code, nur für [`login`].
    #[serde(default)]
    start: String,
}

async fn start_session(ctx: &Ctx) -> ApiResult {
    let token = ctx.sessions.create(ctx.app.clock.now(), ctx.app.clock.synced()).map_err(ApiError::internal)?;
    let mut response = ok(&json!({ "ok": true }))?;
    response.headers_mut().insert(
        header::SET_COOKIE,
        auth::cookie(&token, auth::COOKIE_AGE, ctx.app.config.cookie_secure),
    );
    Ok(response)
}

async fn login(
    State(ctx): State<Ctx>,
    Extension(from): Extension<Remote>,
    Extension(AtHotspot(here)): Extension<AtHotspot>,
    Json(body): Json<Password>,
) -> ApiResult {
    if let Err(wait) = ctx.sessions.attempt(from, ctx.app.clock.mono()) {
        return Ok(auth::too_many(wait));
    }
    let Some(hash) = ctx.app.store.auth_hash() else {
        return Err(ApiError::old(StatusCode::BAD_REQUEST, "no password set"));
    };
    if !body.start.is_empty() {
        if !ctx.sessions.take_start(&body.start, ctx.app.clock.mono()) {
            return Err(ApiError::old(StatusCode::UNAUTHORIZED, "code used or expired"));
        }
        ctx.sessions.forgive(from);
        log::info!("Erste Anmeldung mit dem QR-Code von {}", from.ip);
        return start_session(&ctx).await;
    }
    if !ctx.sessions.verify(body.password, hash).await? {
        log::warn!("Anmeldung mit falschem Passwort von {}", from.ip);
        return Err(ApiError::old(StatusCode::UNAUTHORIZED, "invalid password"));
    }
    ctx.sessions.forgive(from);
    if here {
        ctx.app.device.hotspot_used();
    }
    start_session(&ctx).await
}

async fn logout(
    State(ctx): State<Ctx>,
    headers: HeaderMap,
) -> ApiResult {
    ctx.sessions.end(&headers);
    let mut response = ok(&json!({ "ok": true }))?;
    response
        .headers_mut()
        .insert(header::SET_COOKIE, auth::cookie("", 0, ctx.app.config.cookie_secure));
    Ok(response)
}

async fn setup(
    State(ctx): State<Ctx>,
    Extension(from): Extension<Remote>,
    Json(body): Json<Password>,
) -> ApiResult {
    if let Err(wait) = ctx.sessions.attempt(from, ctx.app.clock.mono()) {
        return Ok(auth::too_many(wait));
    }
    let taken = || ApiError::old(StatusCode::FORBIDDEN, "password already set");
    if ctx.app.store.auth_hash().is_some() {
        return Err(taken());
    }
    auth::check_new_password(&body.password)?;
    let hash = ctx.sessions.hash(body.password, ctx.app.config.bcrypt_cost).await?;
    let store = ctx.app.store.clone();
    match blocking(move || store.set_auth_hash(&hash, true)).await? {
        Ok(()) => {
            adopt_language(&ctx, &body.language).await?;
            log::info!("Passwort gesetzt von {}", from.ip);
            crate::frames::renew(&ctx).await;
            ok(&json!({ "ok": true }))
        }
        Err(StoreError::Conflict) => Err(taken()),
        Err(e) => Err(e.into()),
    }
}

/// A new frame takes the language of whoever sets it up; as long as it has never
/// been in a network, a language sent later wins. One that was set up before the
/// setting existed stays German.
pub(super) async fn adopt_language(ctx: &Ctx, wish: &str) -> ApiResult<()> {
    let old = ctx.app.store.raw_settings();
    if !old.undecided() && (Lang::parse(wish).is_none() || !never_online(ctx).await) {
        return Ok(());
    }
    let lang = Lang::parse(wish).unwrap_or_else(crate::http::lang);
    ctx.write(move |s| s.edit_settings(|x| x.language = lang.code().into())).await?;
    ctx.changed(Change::Settings);
    Ok(())
}

/// No home network yet, and not running with its own hotspot either.
async fn never_online(ctx: &Ctx) -> bool {
    let status = device::call(ctx, |d| d.hotspot_status()).await;
    status.is_ok_and(|s| !s.home_known && !s.own)
}

async fn status(
    State(ctx): State<Ctx>,
    Extension(AtHotspot(here)): Extension<AtHotspot>,
    Extension(on): Extension<OnHotspot>,
    headers: HeaderMap,
) -> ApiResult {
    ok(&json!({
        "password_set": ctx.app.store.auth_hash().is_some(),
        "authenticated": ctx.sessions.check(&headers, ctx.app.clock.now(), ctx.app.clock.synced()),
        // Nur dort lässt sich ein vergessenes Passwort neu setzen.
        "hotspot": here,
        // Auf dem Display steht der Code dafür; `setup`: auch ein anderes WLAN geht.
        "reset": here && ctx.app.device.reset_code_shown(),
        "setup": on.0,
        // Bei mehreren Rahmen steht auf der Anmeldeseite groß, welcher das ist.
        "name": ctx.app.store.prefs().device_name,
        // Die Seite selbst kommt immer aus dem Heimnetz.
        "away": false,
    }))
}

#[derive(Deserialize)]
struct NewPassword {
    #[serde(default)]
    old: String,
    #[serde(default)]
    new: String,
}

async fn password(
    State(ctx): State<Ctx>,
    Extension(from): Extension<Remote>,
    headers: HeaderMap,
    Json(body): Json<NewPassword>,
) -> ApiResult {
    if let Err(wait) = ctx.sessions.attempt(from, ctx.app.clock.mono()) {
        return Ok(auth::too_many(wait));
    }
    auth::check_new_password(&body.new)?;
    if let Some(hash) = ctx.app.store.auth_hash() {
        if !ctx.sessions.verify(body.old, hash).await? {
            return Ok(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "wrong_password",
                say!(de: "Das alte Passwort stimmt nicht.", en: "The old password is not correct."),
            )
            .into_response());
        }
    }
    let hash = ctx.sessions.hash(body.new, ctx.app.config.bcrypt_cost).await?;
    ctx.write(move |s| s.set_auth_hash(&hash, false)).await?;
    crate::frames::renew(&ctx).await;
    ctx.sessions.forgive(from);
    ctx.sessions.end_others(&headers);
    ok(&json!({ "ok": true }))
}
