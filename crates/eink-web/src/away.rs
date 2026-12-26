//! Anfragen, die über die Zentrale von unterwegs kommen: was dort geht und was
//! nicht. Alles ist zu, was nicht in [`AWAY`] steht.

use std::net::IpAddr;

use axum::body::{Body, Bytes, HttpBody};
use axum::extract::{MatchedPath, Request};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use tower_service::Service;

use crate::api::Ctx;
use crate::http::ApiError;

/// Herkunft einer durchgereichten Anfrage. Hängt der Aufrufer von
/// [`answer_away`] an; aus einem Kopf entsteht sie nie.
#[derive(Clone, Debug)]
pub struct Via {
    /// Die eine Adresse des Rahmens bei der Zentrale, ohne Port.
    pub host: String,
    /// Wer dort anfragt, von der Zentrale geprüft.
    pub sender: IpAddr,
}

/// Beantwortet eine durchgereichte Anfrage mit demselben Router wie zu Hause,
/// ohne Umweg über einen Anschluss.
pub async fn answer_away<B>(mut router: axum::Router, via: Via, request: axum::http::Request<B>) -> Response
where
    B: HttpBody<Data = Bytes> + Send + 'static,
    B::Error: Into<axum::BoxError>,
{
    let mut request = request.map(Body::new);
    request.extensions_mut().insert(via);
    match router.call(request).await {
        Ok(response) => response,
        Err(never) => match never {},
    }
}

/// Was unterwegs geht: Route wie in `api::router`, dazu die Methoden.
const AWAY: &[(&str, &str)] = &[
    ("/", "GET"),
    ("/designer", "GET"),
    ("/media", "GET"),
    ("/login", "GET"),
    ("/static/{*path}", "GET"),
    ("/favicon.ico", "GET"),
    ("/health", "GET"),
    ("/api/auth/login", "POST"),
    ("/api/auth/logout", "POST"),
    ("/api/auth/status", "GET"),
    ("/api/designs", "GET POST"),
    ("/api/designs/active", "GET"),
    ("/api/gone-designs", "GET"),
    ("/api/gone-designs/{id}", "DELETE"),
    ("/api/gone-designs/{id}/restore", "POST"),
    ("/api/templates", "GET POST"),
    ("/api/templates/{id}", "GET PATCH DELETE"),
    ("/api/templates/{id}/duplicate", "POST"),
    ("/api/gone-templates", "GET"),
    ("/api/gone-templates/{id}", "DELETE"),
    ("/api/gone-templates/{id}/restore", "POST"),
    ("/api/page-folders", "GET POST"),
    ("/api/page-folders/move", "POST"),
    ("/api/page-folders/{id}", "PATCH DELETE"),
    ("/api/designs/{id}", "GET PUT PATCH DELETE"),
    ("/api/designs/{id}/activate", "POST"),
    ("/api/designs/{id}/duplicate", "POST"),
    ("/api/designs/{id}/file", "GET"),
    ("/api/designs/{id}/file/info", "GET"),
    ("/api/page-file/check", "POST"),
    ("/api/page-file/import", "POST"),
    ("/api/designs/{id}/history", "GET"),
    ("/api/designs/{id}/history/{ts}", "GET"),
    ("/api/designs/{id}/history/{ts}/restore", "POST"),
    ("/api/media/images", "GET"),
    ("/api/media/images/thumb/{f}", "GET"),
    ("/api/media/images/upload", "POST"),
    ("/api/media/images/{f}", "DELETE"),
    ("/api/media/fonts", "GET"),
    ("/api/media/fonts/upload", "POST"),
    ("/api/media/fonts/{f}", "DELETE"),
    ("/image/{f}", "GET"),
    ("/font/{f}", "GET"),
    ("/location_search", "GET"),
    ("/preview", "GET"),
    ("/api/preview_live", "POST"),
    ("/api/render", "POST"),
    ("/api/status", "GET"),
    ("/api/shown.png", "GET"),
    ("/api/thumbs", "GET"),
    ("/api/thumbs/image", "GET"),
    ("/api/show_now", "POST DELETE"),
    ("/api/widget_content", "POST"),
    ("/api/clock/seconds", "POST DELETE"),
    ("/api/widget_layouts/{type}", "GET"),
    ("/settings", "GET"),
    ("/update_settings", "POST"),
    ("/display_profiles", "GET"),
    ("/api/trigger_refresh", "POST"),
    ("/api/hass/config", "GET"),
    ("/api/hass/entities", "GET"),
    ("/api/prefs", "GET PATCH"),
    ("/api/plan", "GET PUT"),
    ("/api/plan/timeline", "GET"),
    ("/api/plan/history", "GET"),
    ("/api/plan/history/{ts}", "GET"),
    ("/api/photos", "GET POST"),
    ("/api/photos/bulk", "POST"),
    ("/api/photos/{f}", "PATCH"),
    ("/api/photos/{f}/panel.png", "GET"),
    ("/api/trash", "GET DELETE"),
    ("/api/trash/erase", "POST"),
    ("/api/trash/{f}/restore", "POST"),
    ("/api/photos/{f}/history", "GET"),
    ("/api/albums", "GET POST"),
    ("/api/albums/{id}", "PATCH DELETE"),
    ("/api/panel", "GET"),
    ("/api/panel/detect", "POST"),
    ("/api/panel/choose", "POST"),
    ("/api/panel/confirm", "POST"),
    ("/api/device/update", "GET"),
    ("/api/device/update/check", "POST"),
    ("/api/device/update/install", "POST"),
    ("/api/device/energy", "GET PATCH"),
    ("/api/device/storage", "GET"),
    ("/api/device/storage/clear", "POST"),
    ("/api/device/storage/optimize", "POST DELETE"),
    ("/api/device/diary", "GET"),
    ("/api/device/restart", "POST"),
    ("/api/device/power_off", "POST"),
    ("/api/zentrale", "GET"),
    // Nur aus. Einschalten geht allein zu Hause, über PATCH.
    ("/api/zentrale/off", "POST"),
    ("/api/frames", "GET"),
    ("/api/frames/lost/{id}", "DELETE"),
    ("/api/frames/lost/{id}/restore", "POST"),
];

/// Was nur zu Hause geht. Zählt nicht zur Entscheidung, sondern zwingt jede
/// neue Route zu einer: Der Test unten verlangt sie in genau einer Liste.
#[cfg(test)]
pub const HOME: &[(&str, &str)] = &[
    ("/setup", "GET"),
    ("/api/auth/setup", "POST"),
    ("/api/auth/password", "POST"),
    ("/api/frame", "GET"),
    ("/api/refresh_status", "GET"),
    ("/api/client_heartbeat", "POST"),
    ("/api/hass/config", "POST"),
    // Zurücksetzen des Passworts geht nur über den Hotspot des Rahmens.
    ("/api/auth/reset", "POST"),
    ("/api/clock", "POST"),
    ("/api/device/hotspot", "GET POST"),
    ("/api/device/hotspot/show", "POST"),
    ("/api/device/hotspot/leave", "POST"),
    ("/api/setup/status", "GET"),
    ("/api/setup/state", "GET"),
    ("/api/setup/finish", "POST"),
    ("/api/setup/rescan", "POST"),
    ("/api/device/wifi", "GET"),
    ("/api/device/wifi/change", "POST"),
    ("/api/device/backup", "GET"),
    ("/api/device/restore", "POST"),
    ("/api/device/reset", "POST"),
    ("/api/remote", "GET"),
    ("/api/remote/connect", "POST"),
    ("/api/remote/disconnect", "POST"),
    ("/api/remote/remove", "POST"),
    ("/api/remote/qr/{what}", "GET"),
    ("/api/zentrale", "PATCH"),
    ("/api/frames/search", "POST"),
    ("/api/frames/pair", "POST DELETE"),
    ("/api/frames/pair/code", "POST"),
    ("/api/frames/pair/keep", "POST"),
    ("/api/frames/{id}", "DELETE"),
    ("/api/peer/hello", "GET"),
    ("/api/peer/pair", "POST"),
    ("/api/peer/x", "POST"),
];

fn listed(route: &str, method: &Method) -> bool {
    let method = if method == Method::HEAD { "GET" } else { method.as_str() };
    AWAY.iter().any(|(r, methods)| *r == route && methods.split(' ').any(|m| m == method))
}

fn refuse(status: StatusCode, code: &str, message: &str) -> Response {
    ApiError::new(status, code, message).into_response()
}

/// Der Wächter für unterwegs. Freigaben fürs Heimnetz (fremde Namen, Hotspot,
/// Client-Token, CORS, Betrieb ohne Passwort) gelten hier nicht.
pub fn check(ctx: &Ctx, via: &Via, request: &Request) -> Result<(), Response> {
    let headers = request.headers();
    let host = only(headers, header::HOST);
    let named = request.uri().authority().is_none_or(|a| a.as_str().eq_ignore_ascii_case(&via.host));
    if !host.is_some_and(|h| h.eq_ignore_ascii_case(&via.host)) || !named {
        return Err(ApiError::old(StatusCode::MISDIRECTED_REQUEST, "unknown host").into_response());
    }
    if ctx.app.store.auth_hash().is_none() {
        return Err(refuse(
            StatusCode::FORBIDDEN,
            "password_first",
            "Von unterwegs geht es erst, wenn der Rahmen ein Passwort hat. Lege es zu Hause unter Gerät fest.",
        ));
    }
    // Die Route, die auch bedient wird: kein zweites Zerlegen des Pfads.
    let method = request.method();
    let route = request.extensions().get::<MatchedPath>().map_or("", |m| m.as_str());
    if !listed(route, method) {
        return Err(refuse(
            StatusCode::FORBIDDEN,
            "nur_zuhause",
            "Das geht nur zu Hause, im WLAN des Rahmens.",
        ));
    }
    let get = method == Method::GET || method == Method::HEAD;
    let public = matches!(
        route,
        "/health" | "/login" | "/favicon.ico" | "/static/{*path}" | "/api/auth/status" | "/api/auth/login"
    );
    if !public && !ctx.sessions.check(headers, ctx.app.clock.now(), ctx.app.clock.synced(), true) {
        return Err(if get && matches!(route, "/" | "/designer" | "/media") {
            (StatusCode::FOUND, [(header::LOCATION, "/login")]).into_response()
        } else {
            ApiError::old(StatusCode::UNAUTHORIZED, "authentication required").into_response()
        });
    }
    if !get && !own_page(headers, &via.host) {
        return Err(ApiError::old(StatusCode::FORBIDDEN, "cross-origin request rejected").into_response());
    }
    Ok(())
}

/// Der Wert eines Kopfs, der genau einmal da sein muss.
fn only(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    let mut all = headers.get_all(name).iter();
    let first = all.next()?.to_str().ok()?;
    all.next().is_none().then_some(first)
}

/// Strenger als zu Hause: Sagt der Browser nichts über die Herkunft, gilt sie
/// als fremd.
fn own_page(headers: &HeaderMap, host: &str) -> bool {
    if !headers.contains_key(header::ORIGIN) {
        return headers.get("sec-fetch-site").is_some_and(|v| v.as_bytes() == b"same-origin");
    }
    let Some(origin) = only(headers, header::ORIGIN) else { return false };
    if origin.strip_prefix("https://") == Some(host) {
        return true;
    }
    // Nur der eigene Rechner, für Tests.
    host.ends_with(".localhost")
        && origin.strip_prefix("http://").and_then(|o| o.strip_prefix(host)).is_some_and(|port| {
            port.is_empty()
                || port.strip_prefix(':').is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// Kein Zwischenspeicher auf dem Weg darf Fotos oder Antworten behalten, und
/// keine Seite nebenan darf sie einbinden.
pub fn seal(path: &str, response: &mut Response) {
    let asset = path.starts_with("/static/") && response.status().is_success();
    let headers = response.headers_mut();
    headers.insert(header::HeaderName::from_static("cross-origin-resource-policy"), HeaderValue::from_static("same-origin"));
    let private = headers
        .get(header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|w| matches!(w.trim(), "private" | "no-store")));
    if !asset && !private {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Alle Routen samt Methoden, aus dem Quelltext gelesen.
    pub fn routes() -> Vec<(String, String)> {
        let mut out = Vec::new();
        for source in [include_str!("api/mod.rs"), include_str!("frames.rs")] {
            for part in source.split(".route(").skip(1) {
                let route = part.split('"').nth(1).unwrap();
                // Bis zur schließenden Klammer des Aufrufs.
                let mut depth = 1;
                let end = part.find(|c| {
                    depth += i32::from(c == '(') - i32::from(c == ')');
                    depth == 0
                });
                let call = &part[..end.unwrap()];
                for (word, method) in
                    [("get(", "GET"), ("post(", "POST"), ("put(", "PUT"), ("patch(", "PATCH"), ("delete(", "DELETE")]
                {
                    let own = |i: usize| !call[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == ':');
                    if call.match_indices(word).any(|(i, _)| own(i)) {
                        out.push((route.to_string(), method.to_string()));
                    }
                }
            }
        }
        out
    }

    #[test]
    fn every_route_is_in_exactly_one_list() {
        let flat = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            list.iter().flat_map(|(r, ms)| ms.split(' ').map(|m| (r.to_string(), m.to_string()))).collect()
        };
        let mut listed = [flat(AWAY), flat(HOME)].concat();
        let mut real = routes();
        assert!(real.len() > 120, "{}", real.len());
        listed.sort();
        real.sort();
        let missing: Vec<_> = real.iter().filter(|r| !listed.contains(r)).collect();
        assert!(missing.is_empty(), "zu Hause oder unterwegs? {missing:?}");
        assert_eq!(listed, real, "doppelt oder ohne Route");
    }
}
