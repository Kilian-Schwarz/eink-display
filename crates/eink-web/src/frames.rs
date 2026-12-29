//! Gleichlauf: `/api/frames…` für die Oberfläche, `/api/peer/…` für andere
//! Rahmen (Vertrag 11.8).

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use axum::extract::{Extension, Path, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::Router;
use eink_core::{say, Keep, MirrorWish, PairRequest, Pairing, PeerError, Take, SHELF_IMAGES};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::api::Ctx;
use crate::guard::Remote;
use crate::http::{blocking, file, message, ok, read_body, reply, ApiError, ApiResult, Json};

/// Eine einzelne Seite kann 2 MB haben, dazu kommt der Umschlag.
const MAX_MESSAGE: usize = 3 << 20;
const MAX_PAIR: usize = 8 << 10;
const SENDER: &str = "x-eink-peer";
const WINDOW: Duration = Duration::from_secs(60);
/// Abgelehnte Umschläge je Minute und Adresse.
const MAX_BAD: u32 = 20;
/// Auskünfte und Kopplungsschritte je Minute und Adresse.
const MAX_ASKED: u32 = 60;
const MAX_ADDRESSES: usize = 256;

pub fn routes() -> Router<Ctx> {
    Router::new()
        .route("/api/frames", get(frames))
        .route("/api/frames/search", post(search))
        .route("/api/frames/pair", post(pair).delete(cancel))
        .route("/api/frames/pair/code", post(code))
        .route("/api/frames/pair/keep", post(keep))
        .route("/api/frames/shared", patch(shared))
        .route("/api/frames/take", get(take_state).delete(take_stop))
        .route("/api/frames/take/resume", post(take_resume))
        .route("/api/frames/take/undo", post(take_undo))
        .route("/api/frames/{id}/shelf/{what}", get(shelf))
        .route("/api/frames/{id}/shelf/{what}/images", get(shelf_images))
        .route("/api/frames/{id}/take", post(take))
        .route("/api/frames/{id}", delete(unpair))
        .route("/api/frames/{id}/mirror", post(mirror))
        .route("/api/frames/lost/{id}", delete(dismiss))
        .route("/api/frames/lost/{id}/restore", post(restore))
        .route("/api/peer/hello", get(hello))
        .route("/api/peer/pair", post(on_pair))
        .route("/api/peer/x", post(on_message))
}

/// Bremse für Anfragen, die niemand angemeldet hat.
pub struct Gate {
    /// Nachrichten, die gerade im Speicher liegen.
    slots: Semaphore,
    seen: Mutex<HashMap<IpAddr, Usage>>,
}

#[derive(Default)]
struct Usage {
    since: Duration,
    asked: u32,
    bad: u32,
    reading: u32,
}

impl Gate {
    pub fn new() -> Self {
        Gate { slots: Semaphore::new(3), seen: Mutex::default() }
    }

    fn with<R>(&self, ip: IpAddr, mono: Duration, f: impl FnOnce(&mut Usage) -> R) -> R {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.len() >= MAX_ADDRESSES && !seen.contains_key(&ip) {
            seen.retain(|_, u| u.reading > 0 || mono.saturating_sub(u.since) < WINDOW);
            if seen.len() >= MAX_ADDRESSES {
                seen.retain(|_, u| u.reading > 0);
            }
        }
        let u = seen.entry(ip).or_default();
        if mono.saturating_sub(u.since) >= WINDOW {
            (u.since, u.asked, u.bad) = (mono, 0, 0);
        }
        f(u)
    }

    fn ask(&self, ip: IpAddr, mono: Duration) -> ApiResult<()> {
        let n = self.with(ip, mono, |u| {
            u.asked += 1;
            u.asked
        });
        if n > MAX_ASKED { Err(slow_down()) } else { Ok(()) }
    }
}

fn slow_down() -> ApiError {
    ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too_many", say!(de: "Zu viele Anfragen. Bitte warte kurz.", en: "Too many requests. Please wait a moment."))
}

/// Zählt laufende Übertragungen je Adresse, auch bei Abbruch.
struct Reading<'a>(&'a Ctx, IpAddr);

impl<'a> Reading<'a> {
    fn start(ctx: &'a Ctx, ip: IpAddr) -> ApiResult<Self> {
        let ok = ctx.gate.with(ip, ctx.app.clock.mono(), |u| {
            let ok = u.bad < MAX_BAD && u.reading < 2;
            u.reading += u32::from(ok);
            ok
        });
        if ok { Ok(Reading(ctx, ip)) } else { Err(slow_down()) }
    }
}

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        self.0.gate.with(self.1, self.0.app.clock.mono(), |u| u.reading = u.reading.saturating_sub(1));
    }
}

/// Für `/api/peer/…` anstelle von Host-Prüfung und Anmeldung: Rahmen schicken
/// nie `Origin`, jeder Browser schon. Keine Webseite kann so Codes auslösen.
pub fn admit(hotspot: bool, headers: &HeaderMap) -> Result<(), Response> {
    if hotspot {
        return Err(ApiError::old(StatusCode::NOT_FOUND, "not found").into_response());
    }
    if headers.contains_key(header::ORIGIN) || headers.contains_key("sec-fetch-site") {
        return Err(ApiError::old(StatusCode::FORBIDDEN, "not for browsers").into_response());
    }
    Ok(())
}

fn refused(e: PeerError) -> ApiError {
    let new = ApiError::new;
    match e {
        PeerError::NotFound => new(StatusCode::NOT_FOUND, "not_found", say!(de: "Dort wurde kein Rahmen gefunden.", en: "No frame was found there.")),
        PeerError::Unreachable => new(
            StatusCode::BAD_GATEWAY,
            "unreachable",
            say!(de: "Der andere Rahmen antwortet nicht. Ist er eingeschaltet und im selben WLAN?", en: "The other frame isn’t responding. Is it switched on and on the same Wi-Fi?"),
        ),
        PeerError::WrongCode { left: 0 } => new(
            StatusCode::BAD_REQUEST,
            "wrong_code",
            say!(de: "Die Zahl war dreimal falsch. Bitte beginne noch einmal von vorn.", en: "The number was wrong three times. Please start again."),
        )
        .with("left", 0),
        PeerError::WrongCode { left } => new(
            StatusCode::BAD_REQUEST,
            "wrong_code",
            say!(de: "Die Zahl stimmt nicht. Schau noch einmal auf das andere Display.", en: "That number isn’t right. Please look at the other display again."),
        )
        .with("left", left),
        PeerError::Expired => {
            new(StatusCode::GONE, "expired", say!(de: "Die Zahl gilt nicht mehr. Bitte beginne noch einmal von vorn.", en: "The number is no longer valid. Please start again."))
        }
        PeerError::TooMany => new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many",
            say!(de: "Der andere Rahmen zeigt gerade keine neue Zahl. Versuche es in einer Stunde noch einmal oder starte ihn neu.", en: "The other frame won’t show a new number right now. Try again in an hour or restart it."),
        ),
        PeerError::Full => new(
            StatusCode::LOCKED,
            "full",
            say!(de: "Einer der Rahmen ist schon mit vier anderen verbunden. Trenne dort erst einen.", en: "One of the frames is already connected to four others. Disconnect one there first."),
        ),
        PeerError::Chain => new(
            StatusCode::CONFLICT,
            "chain",
            say!(de: "Das geht hier nicht. Ein Rahmen, der einem anderen folgt, kann nicht selbst vorgeben, und er kann nur einem folgen.", en: "That isn’t possible here. A frame that follows another one can’t lead, and it can only follow one."),
        ),
        PeerError::NotFollowing => {
            new(StatusCode::CONFLICT, "not_following", say!(de: "Dieser Rahmen folgt gerade keinem anderen.", en: "This frame isn’t following another one right now."))
        }
        PeerError::NotHome => new(
            StatusCode::BAD_REQUEST,
            "not_home",
            say!(de: "Verbinden geht nur im selben WLAN. Diese Adresse liegt nicht im Heimnetz.", en: "Connecting only works on the same Wi-Fi. This address isn’t in your home network."),
        ),
        PeerError::NeedsUpdate => new(
            StatusCode::CONFLICT,
            "needs_update",
            say!(de: "Die beiden Rahmen haben verschiedene Programmversionen. Bitte aktualisiere erst beide.", en: "The two frames have different software versions. Please update both first."),
        ),
        PeerError::NoSpace => new(
            StatusCode::INSUFFICIENT_STORAGE,
            "no_space",
            say!(de: "Auf der Speicherkarte ist zu wenig Platz. Es wurde nichts geändert.", en: "There isn’t enough space on the memory card. Nothing was changed."),
        ),
        PeerError::Unknown => new(
            StatusCode::BAD_GATEWAY,
            "not_trusted",
            say!(de: "Der andere Rahmen konnte sich nicht ausweisen. Es wurde nichts geändert.", en: "The other frame couldn’t prove who it is. Nothing was changed."),
        ),
        PeerError::Busy => new(
            StatusCode::SERVICE_UNAVAILABLE,
            "busy",
            say!(de: "Einer der Rahmen wird gerade schon verbunden. Bitte warte kurz.", en: "One of the frames is already being connected. Please wait a moment."),
        ),
        PeerError::NotAllowed => new(
            StatusCode::FORBIDDEN,
            "not_allowed",
            say!(de: "Der andere Rahmen hat ein älteres Programm. Öffne ihn, geh zu Gerät, Zweiter Rahmen, und tippe auf „Verbinden erlauben“.", en: "The other frame has older software. Open it, go to Settings, Second frame, and tap “Allow connecting”."),
        ),
        PeerError::Closed => new(
            StatusCode::FORBIDDEN,
            "closed",
            say!(de: "Der andere Rahmen zeigt seine Fotos nicht.", en: "The other frame doesn’t show its photos."),
        ),
        PeerError::Invalid => ApiError::invalid("invalid request"),
        PeerError::Io => ApiError::internal("Gleichlauf"),
    }
}

async fn peers<T: Send + 'static>(
    ctx: &Ctx,
    f: impl FnOnce(&dyn eink_core::Peers) -> T + Send + 'static,
) -> ApiResult<T> {
    let peers = ctx.app.peers.clone();
    blocking(move || f(&*peers)).await
}

// --- Oberfläche ---

#[derive(Deserialize)]
struct Ask {
    #[serde(default)]
    ask: String,
}

async fn frames(State(ctx): State<Ctx>, Query(q): Query<Ask>) -> ApiResult {
    let ask = q.ask == "1";
    let mut f = peers(&ctx, move |p| p.frames(ask)).await?;
    // Unterlegene Fassungen können Zugangsdaten enthalten.
    f.lost.iter_mut().for_each(|l| l.doc = None);
    ok(&f)
}

async fn search(State(ctx): State<Ctx>) -> ApiResult {
    ok(&json!({ "found": peers(&ctx, |p| p.search()).await? }))
}

#[derive(Deserialize)]
struct Address {
    addr: String,
    #[serde(default)]
    apart: bool,
}

async fn pair(State(ctx): State<Ctx>, Json(body): Json<Address>) -> ApiResult {
    ok(&peers(&ctx, move |p| p.pair(&body.addr, body.apart)).await?.map_err(refused)?)
}

/// Neues Rahmen-Passwort: Auch die Verbindungen zu anderen Rahmen beginnen neu.
pub async fn renew(ctx: &Ctx) {
    if peers(ctx, |p| p.renew()).await.is_err() {
        log::error!("Gleichlauf: neue Schlüssel nicht vorgemerkt");
    }
}

async fn cancel(State(ctx): State<Ctx>) -> ApiResult {
    peers(&ctx, |p| p.pair_cancel()).await?;
    message(say!(de: "Das Verbinden wurde abgebrochen.", en: "Connecting was cancelled."))
}

#[derive(Deserialize)]
struct Code {
    code: String,
}

async fn code(State(ctx): State<Ctx>, Json(body): Json<Code>) -> ApiResult {
    ok(&peers(&ctx, move |p| p.pair_code(&body.code)).await?.map_err(refused)?)
}

#[derive(Deserialize)]
struct Choice {
    keep: Keep,
}

async fn keep(State(ctx): State<Ctx>, Json(body): Json<Choice>) -> ApiResult {
    let p: Pairing = peers(&ctx, move |p| p.pair_keep(body.keep)).await?.map_err(refused)?;
    Ok(reply(StatusCode::ACCEPTED, &p))
}

#[derive(Deserialize)]
struct Mirror {
    mode: MirrorWish,
}

/// Umstellen, Folgen beenden (`off`), wieder folgen. Geht von überall; die
/// Kopplung selbst bleibt zu Hause.
async fn mirror(State(ctx): State<Ctx>, Path(id): Path<String>, Json(body): Json<Mirror>) -> ApiResult {
    peers(&ctx, move |p| p.mirror(&id, body.mode)).await?.map_err(|e| match e {
        PeerError::NotFound => ApiError::missing(say!(de: "Mit diesem Rahmen ist keiner mehr verbunden.", en: "That frame is no longer connected.")),
        PeerError::Unreachable => ApiError::new(
            StatusCode::BAD_GATEWAY,
            "unreachable",
            say!(de: "Der andere Rahmen hat nicht geantwortet. Sieh gleich noch einmal nach. Hat sich nichts geändert, versuche es noch einmal.", en: "The other frame didn’t respond. Check again in a moment. If nothing has changed, try once more."),
        ),
        e => refused(e),
    })?;
    message(match body.mode {
        MirrorWish::Apart => say!(de: "Jeder Rahmen zeigt jetzt seins.", en: "Each frame now shows its own."),
        MirrorWish::Lead => say!(de: "Der andere Rahmen zeigt jetzt, was dieser zeigt.", en: "The other frame now shows what this one shows."),
        MirrorWish::Follow => say!(de: "Dieser Rahmen zeigt jetzt, was der andere zeigt.", en: "This frame now shows what the other one shows."),
        MirrorWish::Off => say!(de: "Dieser Rahmen folgt nicht mehr. Das letzte Bild bleibt, bis er selbst etwas Neues zeigt, höchstens einen Tag.", en: "This frame no longer follows. The last picture stays until it shows something new of its own, for one day at most."),
    })
}

// --- Stöbern und Übernehmen ---

/// Wie [`refused`], aber gekoppelt wird hier niemand.
fn not_shown(e: PeerError) -> ApiError {
    let new = ApiError::new;
    match e {
        PeerError::NotFound => ApiError::missing(say!(de: "Mit diesem Rahmen ist keiner mehr verbunden.", en: "That frame is no longer connected.")),
        PeerError::Unreachable => {
            new(StatusCode::BAD_GATEWAY, "unreachable", say!(de: "Der andere Rahmen ist gerade nicht erreichbar.", en: "The other frame can’t be reached right now."))
        }
        PeerError::NeedsUpdate => {
            new(StatusCode::CONFLICT, "needs_update", say!(de: "Der andere Rahmen braucht erst ein Update.", en: "The other frame needs an update first."))
        }
        PeerError::NoSpace => new(
            StatusCode::INSUFFICIENT_STORAGE,
            "no_space",
            say!(de: "Hier ist kein Platz mehr für weitere Fotos.", en: "There is no more room for photos here."),
        ),
        PeerError::Unknown => new(
            StatusCode::BAD_GATEWAY,
            "not_trusted",
            say!(de: "Die beiden Rahmen sind nicht mehr verbunden.", en: "The two frames are no longer connected."),
        ),
        PeerError::Busy => {
            new(StatusCode::CONFLICT, "busy", say!(de: "Es werden gerade schon Fotos übernommen.", en: "Photos are already being copied."))
        }
        e => refused(e),
    }
}

#[derive(Deserialize)]
struct PageOf {
    #[serde(default)]
    page: u32,
    /// Bei Fotos: nur die aus diesem Album.
    #[serde(default)]
    album: String,
}

async fn shelf(State(ctx): State<Ctx>, Path((id, what)): Path<(String, String)>, Query(q): Query<PageOf>) -> ApiResult {
    let what = match what.as_str() {
        "photos" if !q.album.is_empty() => format!("album:{}", q.album),
        w if w.contains(':') => return Err(ApiError::invalid("invalid shelf")),
        _ => what,
    };
    ok(&peers(&ctx, move |p| p.shelf(&id, &what, q.page)).await?.map_err(not_shown)?)
}

#[derive(Deserialize)]
struct Ids {
    /// JSON-Liste: In Namen darf ein Komma stehen.
    ids: String,
}

async fn shelf_images(State(ctx): State<Ctx>, Path((id, what)): Path<(String, String)>, Query(q): Query<Ids>) -> ApiResult {
    let ids: Vec<String> = serde_json::from_str(&q.ids).map_err(|_| ApiError::invalid("invalid ids"))?;
    if ids.is_empty() || ids.len() > SHELF_IMAGES {
        return Err(ApiError::invalid("1 to 12 ids"));
    }
    let found = peers(&ctx, move |p| p.shelf_images(&id, &what, &ids)).await?.map_err(not_shown)?;
    let images: Vec<_> = found
        .into_iter()
        .map(|(id, b)| {
            let kind = if b.starts_with(b"\x89PNG") { "png" } else { "jpeg" };
            json!({ "id": id, "src": format!("data:image/{kind};base64,{}", base64(&b)) })
        })
        .collect();
    ok(&json!({ "images": images }))
}

fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i > c.len() { '=' } else { ABC[(n >> (18 - 6 * i)) as usize & 63] as char });
        }
    }
    out
}

/// Der Stand, bei einem Abriss mit Grund.
fn told(t: &Take) -> ApiResult<serde_json::Value> {
    let mut v = serde_json::to_value(t).map_err(|_| ApiError::internal("Übernehmen"))?;
    if let Some(e) = t.error {
        v["error"] = not_shown(e).body();
    }
    Ok(v)
}

#[derive(Deserialize)]
struct Wanted {
    what: String,
    ids: Vec<String>,
    #[serde(default)]
    show: bool,
}

async fn take(State(ctx): State<Ctx>, via: Option<Extension<crate::away::Via>>, Path(id): Path<String>, Json(body): Json<Wanted>) -> ApiResult {
    if via.is_some() && body.show {
        ctx.bremse.nehmen(ctx.app.clock.mono())?;
    }
    let t = peers(&ctx, move |p| p.take(&id, &body.what, &body.ids, body.show)).await?.map_err(not_shown)?;
    Ok(reply(StatusCode::ACCEPTED, &told(&t)?))
}

async fn take_state(State(ctx): State<Ctx>) -> ApiResult {
    ok(&told(&peers(&ctx, |p| p.take_state()).await?)?)
}

async fn take_stop(State(ctx): State<Ctx>) -> ApiResult {
    ok(&told(&peers(&ctx, |p| p.take_stop()).await?)?)
}

fn nothing_there(e: PeerError) -> ApiError {
    match e {
        PeerError::NotFound => ApiError::missing(say!(de: "Da ist nichts mehr zu tun.", en: "There is nothing left to do.")),
        e => not_shown(e),
    }
}

async fn take_resume(State(ctx): State<Ctx>) -> ApiResult {
    let t = peers(&ctx, |p| p.take_resume()).await?.map_err(nothing_there)?;
    Ok(reply(StatusCode::ACCEPTED, &told(&t)?))
}

async fn take_undo(State(ctx): State<Ctx>) -> ApiResult {
    ok(&told(&peers(&ctx, |p| p.take_undo()).await?.map_err(nothing_there)?)?)
}

#[derive(Deserialize)]
struct Switch {
    on: bool,
}

/// Steht nicht in `routen.rs`: nur zu Hause.
async fn shared(State(ctx): State<Ctx>, Json(body): Json<Switch>) -> ApiResult {
    peers(&ctx, move |p| p.let_look(body.on)).await?.map_err(not_shown)?;
    ok(&json!({ "may_look": body.on }))
}

async fn unpair(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    peers(&ctx, move |p| p.unpair(&id)).await?.map_err(refused)?;
    message(say!(de: "Die Rahmen sind getrennt. Beide behalten alle Inhalte.", en: "The frames are disconnected. Both keep all their content."))
}

fn no_version(e: PeerError) -> ApiError {
    match e {
        PeerError::NotFound => ApiError::missing(say!(de: "Diese Fassung gibt es nicht mehr.", en: "That version no longer exists.")),
        e => refused(e),
    }
}

async fn restore(State(ctx): State<Ctx>, Path(id): Path<u32>) -> ApiResult {
    peers(&ctx, move |p| p.restore_lost(id)).await?.map_err(no_version)?;
    message(say!(de: "Deine Fassung gilt jetzt auf allen Rahmen.", en: "Your version now applies on all frames."))
}

async fn dismiss(State(ctx): State<Ctx>, Path(id): Path<u32>) -> ApiResult {
    peers(&ctx, move |p| p.dismiss_lost(id)).await?.map_err(no_version)?;
    message(say!(de: "Erledigt.", en: "Done."))
}

// --- Andere Rahmen ---

async fn hello(State(ctx): State<Ctx>, Extension(Remote { ip, .. }): Extension<Remote>) -> ApiResult {
    ctx.gate.ask(ip, ctx.app.clock.mono())?;
    let mut card = peers(&ctx, |p| p.hello()).await?;
    card.addr.clear();
    ok(&card)
}

async fn on_pair(
    State(ctx): State<Ctx>,
    Extension(Remote { ip, .. }): Extension<Remote>,
    request: Request,
) -> ApiResult {
    ctx.gate.ask(ip, ctx.app.clock.mono())?;
    if !eink_core::peer::home_ip(ip) {
        return Err(refused(PeerError::NotHome));
    }
    let bytes = read_body(request, MAX_PAIR).await?;
    let body: PairRequest =
        serde_json::from_slice(&bytes).map_err(|_| ApiError::invalid("invalid request body"))?;
    match peers(&ctx, move |p| p.on_pair(body)).await? {
        Ok(r) => ok(&r),
        // Hier zählt der Status, den der andere Rahmen auswertet.
        Err(PeerError::WrongCode { left }) => {
            Err(ApiError::new(StatusCode::UNAUTHORIZED, "wrong_code", "wrong code").with("left", left))
        }
        Err(PeerError::Unknown) => Err(ApiError::invalid("invalid request")),
        Err(e) => Err(refused(e)),
    }
}

async fn on_message(
    State(ctx): State<Ctx>,
    Extension(Remote { ip, .. }): Extension<Remote>,
    request: Request,
) -> ApiResult {
    let _reading = Reading::start(&ctx, ip)?;
    let unknown = || {
        ctx.gate.with(ip, ctx.app.clock.mono(), |u| u.bad += 1);
        ApiError::new(StatusCode::UNAUTHORIZED, "unknown_peer", "unknown peer")
    };
    let from = request.headers().get(SENDER).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    // Ohne bekannten Absender wird der Körper gar nicht erst gelesen.
    if !ctx.app.peers.knows(&from) {
        return Err(unknown());
    }
    let busy = || ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "busy", "busy");
    let _slot = timeout(Duration::from_secs(10), ctx.gate.slots.acquire())
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(busy)?;
    let sealed = timeout(Duration::from_secs(30), read_body(request, MAX_MESSAGE)).await.map_err(|_| busy())??;
    match peers(&ctx, move |p| p.on_message(&from, sealed)).await? {
        Ok(bytes) => Ok(file("application/octet-stream", bytes)),
        Err(PeerError::Unknown) => Err(unknown()),
        Err(e) => Err(refused(e)),
    }
}
