//! „Von unterwegs erreichbar“: VPN einrichten, trennen, entfernen.

use eink_core::say;
use eink_core::text::speaking;
use axum::extract::{ConnectInfo, Extension, Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use eink_core::ports::PortError;
use eink_core::{RemotePort, RemoteRequest};
use qrcodegen::{QrCode, QrCodeEcc};
use serde_json::json;

use super::Ctx;
use crate::http::{accepted, blocking, file, lang, ok, ApiError, ApiResult, Json};
use crate::server::Peer;

async fn call<T: Send + 'static>(
    ctx: &Ctx,
    f: impl FnOnce(&dyn RemotePort) -> Result<T, PortError> + Send + 'static,
) -> ApiResult<T> {
    let remote = ctx.app.remote.clone();
    Ok(blocking(move || f(&*remote)).await??)
}

pub async fn get(State(ctx): State<Ctx>, peer: Option<Extension<ConnectInfo<Peer>>>) -> ApiResult {
    let status = call(&ctx, |r| r.status()).await?;
    let mut out = speaking(lang(), || serde_json::to_value(&status)).map_err(ApiError::internal)?;
    // Ohne Passwort bleibt der Fernzugriff zu, siehe `guard`.
    out["password_set"] = json!(ctx.app.store.auth_hash().is_some());
    // Wer gerade über das VPN hier ist, verliert beim Trennen die Verbindung.
    out["here"] = json!(peer.is_some_and(|p| ctx.app.remote.over_tunnel(p.0 .0.local.ip().to_canonical())));
    ok(&out)
}

pub async fn connect(State(ctx): State<Ctx>, Json(mut body): Json<RemoteRequest>) -> ApiResult {
    if ctx.app.store.auth_hash().is_none() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "password_first",
            say!(de: "Lege zuerst ein Passwort für den Rahmen fest. Ohne Passwort gibt es keinen Zugriff von unterwegs.", en: "Set a password for the frame first. Without one there is no access from away."),
        ));
    }
    body.name = ctx.app.store.prefs().device_name;
    call(&ctx, |r| r.connect(body)).await?;
    accepted(say!(de: "Der Fernzugriff wird eingerichtet.", en: "Remote access is being set up."))
}

pub async fn disconnect(State(ctx): State<Ctx>) -> ApiResult {
    call(&ctx, |r| r.disconnect()).await?;
    accepted(say!(de: "Der Fernzugriff wird getrennt.", en: "Remote access is being disconnected."))
}

pub async fn remove(State(ctx): State<Ctx>) -> ApiResult {
    call(&ctx, |r| r.remove()).await?;
    accepted(say!(de: "Der Fernzugriff wird entfernt.", en: "Remote access is being removed."))
}

/// QR-Code der Anmeldeseite (`login`) oder der eigenen Adresse (`address`).
/// Freie Texte nimmt der Endpunkt nicht an.
pub async fn qr(State(ctx): State<Ctx>, Path(what): Path<String>, headers: HeaderMap) -> ApiResult {
    let status = call(&ctx, |r| r.status()).await?;
    let text = match what.as_str() {
        "login" => status.login_url,
        "address" => status.address.map(|ip| {
            let port = headers
                .get(header::HOST)
                .and_then(|h| h.to_str().ok()?.rsplit_once(':')?.1.parse::<u16>().ok())
                .filter(|p| *p != 80)
                .map_or(String::new(), |p| format!(":{p}"));
            if ip.is_ipv6() { format!("http://[{ip}]{port}") } else { format!("http://{ip}{port}") }
        }),
        _ => None,
    };
    let text = text.ok_or_else(|| ApiError::missing(say!(de: "Dafür gibt es gerade keinen QR-Code.", en: "There is no QR code for this right now.")))?;
    let code = QrCode::encode_text(&text, QrCodeEcc::Medium).map_err(|_| ApiError::missing(say!(de: "Der Link ist für einen QR-Code zu lang.", en: "The link is too long for a QR code.")))?;
    Ok(svg(&code))
}

fn svg(code: &QrCode) -> Response {
    let n = code.size();
    let full = n + 8;
    let mut path = String::new();
    for y in 0..n {
        for x in (0..n).filter(|x| code.get_module(*x, y)) {
            path += &format!("M{} {}h1v1h-1z", x + 4, y + 4);
        }
    }
    file(
        "image/svg+xml",
        format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {full} {full}\" shape-rendering=\"crispEdges\"><path fill=\"#fff\" d=\"M0 0h{full}v{full}H0z\"/><path d=\"{path}\"/></svg>"),
    )
}
