//! Einrichtung über den Hotspot und die Geräteverwaltung.

use eink_core::say;
use std::io::{self, Read};
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes};
use axum::extract::{Extension, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use eink_core::ports::{DevicePort, HotspotConfig, PortError};
use eink_core::{Change, ConnectError, Credentials, Lang, Place, Settings};
use http_body::{Body as HttpBody, Frame};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc;

use super::settings::valid_prefs;
use super::Ctx;
use crate::auth;
use crate::guard::OnHotspot;
use crate::http::{
    accepted, blocking, multipart, next_chunk, next_field, ok, ApiError, ApiResult, Json,
};

/// Der Dienst prüft den freien Platz; das hier ist nur die äußere Grenze.
const MAX_BACKUP: u64 = 4 << 30;

/// Ob noch niemand etwas eingestellt hat; im Zweifel nicht.
fn untouched(s: &Settings) -> bool {
    [
        &s.display_type,
        &s.refresh_cron,
        &s.render_quality,
        &s.dither_algorithm,
        &s.calibration,
        &s.panel_image_mode,
        &s.sleep_start,
        &s.sleep_end,
    ]
    .iter()
    .all(|f| f.is_empty())
        && (s.refresh_interval == 0 || s.refresh_interval == eink_core::settings::DEFAULT_REFRESH_INTERVAL)
}

pub async fn setup_status(State(ctx): State<Ctx>) -> ApiResult {
    let store = ctx.app.store.clone();
    let (password_set, completed, fresh) = blocking(move || {
        let raw = store.raw_settings();
        let password = store.auth_hash().is_some();
        let fresh = !password
            && !raw.setup_completed
            && untouched(&raw)
            && store.is_pristine()
            && store.images().iter().all(|m| eink_core::is_bundled(&m.filename))
            && store.fonts().is_empty();
        (password, raw.setup_completed, fresh)
    })
    .await?;
    let now = ctx.local_now();
    ok(&json!({
        "wizard": fresh,
        "password_set": password_set,
        "setup_completed": completed,
        "server_time": format!("{}", now.strftime("%Y-%m-%dT%H:%M:%S%:z")),
        "server_timezone": now.time_zone().iana_name().unwrap_or(""),
        "hotspot": ctx.app.device.hotspot_active(),
    }))
}

/// Ruft den Dienst abseits des Web-Fadens auf.
pub(super) async fn call<T: Send + 'static>(
    ctx: &Ctx,
    f: impl FnOnce(&dyn DevicePort) -> Result<T, PortError> + Send + 'static,
) -> ApiResult<T> {
    let device = ctx.app.device.clone();
    Ok(blocking(move || f(&*device)).await??)
}

pub async fn setup_state(State(ctx): State<Ctx>) -> ApiResult {
    let p = call(&ctx, |d| d.setup_progress()).await?;
    let problem = p.problem.map(|e| match e {
        ConnectError::WrongPassword => "wrong_password",
        ConnectError::NotFound => "not_found",
        ConnectError::NoAddress => "no_address",
        ConnectError::Other(e) if e == "wpa3_only" => "wpa3_only",
        ConnectError::Other(e) if e == "needs_user" => "needs_user",
        ConnectError::Other(e) if e == "wep_only" => "wep_only",
        ConnectError::Other(e) if e == "home_unreachable" => "home_unreachable",
        // Die Meldung des Systems ist nichts für die Einrichtungsseite.
        ConnectError::Timeout | ConnectError::Other(_) => "timeout",
    });
    // Warum der eigene Hotspot nach der Probe zurückgenommen wurde.
    let hotspot_problem = call(&ctx, |d| d.hotspot_status()).await.ok().and_then(|s| s.problem);
    let prefs = ctx.app.store.prefs();
    let needs_password = ctx.app.store.auth_hash().is_none();
    // Only where the answer counts, see `setup_finish`.
    let reports = if needs_password || super::never_online(&ctx).await {
        call(&ctx, |d| d.update_status()).await.ok().filter(|u| u.enabled && !u.service.is_empty())
    } else {
        None
    };
    ok(&json!({
        "hotspot_problem": hotspot_problem,
        "state": p.state,
        "networks": p.networks,
        "problem": problem,
        "name": prefs.device_name,
        "needs_password": needs_password,
        // Whom the frame will report to, and whether it is still on.
        "reports": reports.map(|u| json!({ "service": u.service, "on": prefs.usage_reports != Some(false) })),
    }))
}

/// Körper von `POST /api/setup/finish`.
#[derive(Deserialize)]
pub struct Finish {
    /// `de` or `en` for the display; without it the language of the browser.
    #[serde(default)]
    language: String,
    #[serde(default)]
    wifi: Option<Credentials>,
    /// Statt `wifi`: dauerhaft nur mit eigenem Hotspot, ohne Internet.
    #[serde(default)]
    hotspot: Option<HotspotConfig>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    timezone: String,
    #[serde(default)]
    place: Option<Place>,
    #[serde(default)]
    template: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    holiday_state: Option<String>,
    /// Only if someone touched the switch for reports.
    #[serde(default)]
    usage_reports: Option<bool>,
}

/// Foto mit Datum, dazu das Wetter, sobald der Ort bekannt ist.
const FIRST_PAGE: &str = "foto-datum";

enum Target {
    Home(Credentials),
    Own(HotspotConfig),
}

/// `finish` und `rescan` nur vom Hotspot aus.
fn need_hotspot(on: OnHotspot) -> ApiResult<()> {
    if on.0 {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::CONFLICT,
            "not_hotspot",
            say!(de: "Das geht nur, während der Rahmen sein eigenes WLAN anbietet.", en: "This only works while the frame offers its own Wi-Fi."),
        ))
    }
}

pub async fn setup_finish(
    State(ctx): State<Ctx>,
    Extension(on): Extension<OnHotspot>,
    Json(mut body): Json<Finish>,
) -> ApiResult {
    need_hotspot(on)?;
    let to = match (body.wifi.take(), body.hotspot.take()) {
        (_, Some(own)) => {
            super::hotspot::valid(&own).map_err(ApiError::invalid)?;
            Target::Own(own)
        }
        (Some(wifi), None) => {
            let password = wifi.password.as_deref().unwrap_or("");
            if wifi.ssid.is_empty() || wifi.ssid.len() > 32 || wifi.ssid.contains('\0') {
                return Err(ApiError::invalid(say!(de: "Bitte wähle ein WLAN.", en: "Please choose a Wi-Fi network.")));
            }
            if !password.is_empty() && !(8..=64).contains(&password.len()) {
                return Err(ApiError::invalid(say!(de: "Ein WLAN-Passwort hat 8 bis 63 Zeichen.", en: "A Wi-Fi password has 8 to 63 characters.")));
            }
            Target::Home(wifi)
        }
        (None, None) => return Err(ApiError::invalid(say!(de: "Bitte wähle ein WLAN.", en: "Please choose a Wi-Fi network."))),
    };
    // Danach ändert die Einrichtung nur noch das WLAN: Sie ist ohne Anmeldung
    // offen für alle, die das Display sehen.
    let new = ctx.app.store.auth_hash().is_none();
    let first = new || super::never_online(&ctx).await;
    if !first {
        body.timezone.clear();
        body.name.clear();
        (body.place, body.holiday_state, body.template) = (None, None, None);
    }
    let lang = Lang::parse(&body.language).unwrap_or_else(crate::http::lang);
    let (zone, place, name) = (body.timezone.clone(), body.place.clone(), body.name.trim().to_string());
    let (state, reports) = (body.holiday_state.take(), body.usage_reports.filter(|_| first));
    let fill = move |prefs: &mut eink_core::Prefs| {
        if !zone.is_empty() {
            prefs.timezone.clone_from(&zone);
        }
        if place.is_some() {
            prefs.place.clone_from(&place);
        }
        if !name.is_empty() {
            prefs.device_name.clone_from(&name);
        } else if first && prefs.device_name == eink_core::Prefs::default().device_name {
            prefs.device_name = lang.pick("Bilderrahmen", "Picture-frame").into();
        }
        if let Some(state) = &state {
            prefs.holiday_state.clone_from(state);
        }
        match reports {
            Some(false) => (prefs.usage_reports, prefs.usage_text) = (Some(false), None),
            // Leaving it on is no consent, only the end of a no.
            Some(true) if prefs.usage_reports == Some(false) => prefs.usage_reports = None,
            _ => {}
        }
    };
    let mut wanted = ctx.app.store.prefs();
    fill(&mut wanted);
    valid_prefs(&wanted).map_err(ApiError::invalid)?;

    // Ein vorhandenes Passwort bleibt: Wer nur das WLAN wechselt, ändert es nicht.
    let hash = if new {
        let password = body.password.take().filter(|p| !p.is_empty()).ok_or_else(|| {
            ApiError::invalid(say!(de: "Bitte lege ein Passwort für den Rahmen fest.", en: "Please set a password for the frame."))
        })?;
        auth::check_new_password(&password)
            .map_err(|_| ApiError::invalid(say!(de: "Das Passwort ist zu lang.", en: "The password is too long.")))?;
        Some(ctx.sessions.hash(password, ctx.app.config.bcrypt_cost).await?)
    } else {
        None
    };
    body.password = None;
    // Schön auch ohne Ort und eigene Fotos. Ein zweiter Versuch mit dem WLAN
    // legt keine zweite Seite an.
    let store = ctx.app.store.clone();
    let template = if first && blocking(move || store.is_pristine()).await? {
        Some(body.template.take().unwrap_or_else(|| FIRST_PAGE.into()))
    } else {
        None
    };
    // Wer den Rahmen gerade einrichtet, muss sich danach nicht noch anmelden.
    let mono = ctx.app.clock.mono();
    let start = matches!(to, Target::Home(_)) && (new || (first && ctx.sessions.start_open(mono)));
    super::adopt_language(&ctx, &body.language).await?;
    ctx.write(move |s| {
        if let Some(hash) = hash {
            s.set_auth_hash(&hash, true)?;
        }
        // Das Passwort zu verschlüsseln dauert: Was inzwischen gespeichert wurde, bleibt.
        s.edit_prefs(fill)?;
        s.edit_settings(|x| x.setup_completed = true)
    })
    .await?;
    ctx.changed(Change::Settings);
    match to {
        Target::Home(wifi) => {
            if start {
                let start = ctx.sessions.new_start(mono).map_err(ApiError::internal)?;
                call(&ctx, move |d| {
                    d.sign_in_with(start);
                    Ok(())
                })
                .await?;
            }
            call(&ctx, move |d| d.connect(wifi, template)).await?;
            accepted(say!(de: "Der Rahmen verbindet sich jetzt mit deinem WLAN.", en: "The frame is now connecting to your Wi-Fi."))
        }
        Target::Own(own) => {
            call(&ctx, move |d| d.set_hotspot(own)).await?;
            accepted(say!(de: "Der Rahmen öffnet jetzt seinen eigenen Hotspot.", en: "The frame is now opening its own hotspot."))
        }
    }
}

pub async fn setup_rescan(State(ctx): State<Ctx>, Extension(on): Extension<OnHotspot>) -> ApiResult {
    need_hotspot(on)?;
    call(&ctx, |d| d.rescan()).await?;
    accepted(say!(de: "Der Rahmen sucht neu. Sein WLAN ist etwa 15 Sekunden weg.", en: "The frame is searching again. Its Wi-Fi is gone for about 15 seconds."))
}

pub(super) fn managed(ctx: &Ctx) -> ApiResult<()> {
    if ctx.app.config.manage_device {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::CONFLICT,
            "not_managed",
            say!(de: "Diese Funktion gibt es nur auf Rahmen mit dem fertigen Speicherkarten-Abbild.", en: "This feature is only available on frames with the ready-made memory card image."),
        ))
    }
}

pub async fn wifi(State(ctx): State<Ctx>) -> ApiResult {
    managed(&ctx)?;
    ok(&call(&ctx, |d| d.status()).await?)
}

pub async fn wifi_change(State(ctx): State<Ctx>) -> ApiResult {
    managed(&ctx)?;
    call(&ctx, |d| d.open_hotspot()).await?;
    accepted(say!(de: "Der Rahmen öffnet jetzt sein eigenes WLAN. Folge der Anleitung auf dem Display.", en: "The frame is now opening its own Wi-Fi. Follow the steps on the display."))
}

/// Updates gehen auch ohne Geräteverwaltung, sobald `eink-launch` startet.
pub async fn update(State(ctx): State<Ctx>) -> ApiResult {
    ok(&call(&ctx, |d| d.update_status()).await?)
}

pub async fn update_check(State(ctx): State<Ctx>) -> ApiResult {
    ok(&call(&ctx, |d| d.check_update()).await?)
}

pub async fn update_install(State(ctx): State<Ctx>) -> ApiResult {
    call(&ctx, |d| d.install_update()).await?;
    accepted(say!(de: "Das Update läuft. Der Rahmen startet danach neu.", en: "The update is running. The frame restarts afterward."))
}

pub async fn restart(State(ctx): State<Ctx>) -> ApiResult {
    managed(&ctx)?;
    call(&ctx, |d| d.reboot()).await?;
    accepted(say!(de: "Der Rahmen startet neu.", en: "The frame is restarting."))
}

pub async fn power_off(State(ctx): State<Ctx>) -> ApiResult {
    managed(&ctx)?;
    call(&ctx, |d| d.power_off()).await?;
    accepted(say!(de: "Der Rahmen schaltet sich aus. Das Bild bleibt stehen.", en: "The frame is shutting down. The picture stays."))
}

#[derive(Deserialize)]
pub struct Reset {
    #[serde(default)]
    confirm: String,
    #[serde(default)]
    keep_photos: bool,
}

pub async fn reset(State(ctx): State<Ctx>, Json(body): Json<Reset>) -> ApiResult {
    managed(&ctx)?;
    if !matches!(body.confirm.as_str(), "ZURÜCKSETZEN" | "RESET") {
        return Err(ApiError::invalid(say!(de: "Bitte bestätige mit dem Wort ZURÜCKSETZEN.", en: "Please confirm with the word RESET.")));
    }
    let peers = ctx.app.peers.clone();
    crate::http::blocking(move || peers.leave()).await?;
    call(&ctx, move |d| d.factory_reset(body.keep_photos)).await?;
    accepted(say!(de: "Der Rahmen wird zurückgesetzt.", en: "The frame is being reset."))
}

/// Antwortkörper, den ein blockierender Faden füllt. Geht der Client, endet
/// der Faden beim nächsten Stück.
struct Download(mpsc::Receiver<io::Result<Bytes>>);

impl HttpBody for Download {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<io::Result<Frame<Bytes>>>> {
        self.0.poll_recv(cx).map(|c| c.map(|c| c.map(Frame::data)))
    }
}

/// Liest stückweise; ein Lesefehler bricht die Verbindung ab, damit eine halbe
/// Datei nicht wie eine ganze aussieht.
fn pump(mut from: Box<dyn Read + Send>, to: mpsc::Sender<io::Result<Bytes>>) {
    let mut buf = vec![0; 64 << 10];
    loop {
        let chunk = match from.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => Ok(Bytes::copy_from_slice(&buf[..n])),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                log::error!("Sicherung: {e}");
                Err(e)
            }
        };
        let failed = chunk.is_err();
        if to.blocking_send(chunk).is_err() || failed {
            return;
        }
    }
}

pub async fn backup(State(ctx): State<Ctx>) -> ApiResult {
    let from = call(&ctx, |d| d.backup()).await?;
    let (tx, rx) = mpsc::channel(2);
    tokio::task::spawn_blocking(move || pump(from, tx));
    let mut response = Response::new(Body::new(Download(rx)));
    let name = format!("attachment; filename=\"eink-display-{}.tar\"", ctx.local_now().date());
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/x-tar"));
    if let Ok(name) = HeaderValue::from_str(&name) {
        headers.insert(header::CONTENT_DISPOSITION, name);
    }
    Ok(response)
}

/// Stücke der hochgeladenen Datei für den blockierenden Leser. Ohne das
/// Schlusszeichen (`Ok(None)`) endet das Lesen mit einem Fehler.
struct Pipe {
    chunks: mpsc::Receiver<Option<Bytes>>,
    current: Bytes,
    done: bool,
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.current.is_empty() && !self.done {
            match self.chunks.blocking_recv() {
                Some(Some(chunk)) => self.current = chunk,
                Some(None) => self.done = true,
                None => return Err(io::ErrorKind::UnexpectedEof.into()),
            }
        }
        let n = buf.len().min(self.current.len());
        buf[..n].copy_from_slice(&self.current.split_to(n));
        Ok(n)
    }
}

/// Die Sicherung strömt an den Dienst, sie liegt nie ganz im Speicher.
pub async fn restore(State(ctx): State<Ctx>, request: Request) -> ApiResult {
    let mut form = multipart(request).await?;
    let missing = || ApiError::invalid(say!(de: "Es kam keine Datei an.", en: "No file arrived."));
    let mut field = loop {
        let field = next_field(&mut form).await?.ok_or_else(missing)?;
        if field.name() == Some("file") {
            break field;
        }
    };
    let (tx, rx) = mpsc::channel(4);
    let device = ctx.app.device.clone();
    let worker = tokio::task::spawn_blocking(move || {
        device.restore(&mut Pipe { chunks: rx, current: Bytes::new(), done: false })
    });
    let mut total = 0u64;
    loop {
        match next_chunk(&mut field).await? {
            Some(chunk) => {
                total += chunk.len() as u64;
                if total > MAX_BACKUP {
                    return Err(ApiError::too_large());
                }
                // Der Dienst hat aufgehört zu lesen: Sein Ergebnis zählt.
                if tx.send(Some(chunk)).await.is_err() {
                    break;
                }
            }
            None => {
                let _ = tx.send(None).await;
                break;
            }
        }
    }
    drop(tx);
    let report = worker.await.map_err(ApiError::internal)??;
    ctx.changed(Change::All);
    ok(&json!(report))
}
