//! Der eine Wächter vor allen Routen (Vertrag 3.1, Reihenfolge verbindlich).

use eink_core::say;
use std::net::IpAddr;

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::api::Ctx;
use crate::assets;
use crate::away::{self, Via};
use crate::http::{blocking, ApiError};
use crate::server::Peer;

/// Nur Endungen, die niemand im Internet kaufen kann. `.box` gehört nicht dazu,
/// `.fritz.box` ist die eine Ausnahme: Die Adresse hat AVM.
pub(crate) const LOCAL_SUFFIXES: [&str; 6] =
    [".local", ".fritz.box", ".lan", ".home", ".home.arpa", ".internal"];

/// Wer anfragt, für die Ratenbegrenzung. `X-Forwarded-For` zählt nicht.
#[derive(Clone, Copy)]
pub struct Remote {
    pub ip: IpAddr,
    /// Kommt über die Zentrale, siehe `away`.
    pub away: bool,
}

/// Die Anfrage läuft über den Hotspot des Rahmens, gleich in welcher Betriebsart.
#[derive(Clone, Copy)]
pub struct AtHotspot(pub bool);

/// Die Anfrage läuft über den Hotspot, und der dient gerade der Einrichtung.
#[derive(Clone, Copy)]
pub struct OnHotspot(pub bool);

pub async fn guard(State(ctx): State<Ctx>, mut request: Request, next: Next) -> Response {
    let peer = request.extensions().get::<ConnectInfo<Peer>>().map(|c| c.0.clone());
    let _busy = peer.as_ref().map(|p| p.conn.busy());
    let path = request.uri().path().to_string();
    if let Some(via) = request.extensions().get::<Via>().cloned() {
        request.extensions_mut().insert(Remote { ip: IpAddr::from([0, 0, 0, 0]), away: true });
        request.extensions_mut().insert(AtHotspot(false));
        request.extensions_mut().insert(OnHotspot(false));
        let mut response = match away::check(&ctx, &via, &mut request) {
            Ok(None) => next.run(request).await,
            Ok(Some(z)) => match away::herein(&ctx, &z, request).await {
                Ok(request) => away::filter(&ctx, z, next.run(request).await).await,
                Err(refused) => away::fester_satz(refused).await,
            },
            Err(refused) => refused,
        };
        harden(&path, &mut response);
        away::seal(&path, &mut response);
        return response;
    }
    request.extensions_mut().insert(Remote {
        ip: peer.as_ref().map_or(IpAddr::from([0, 0, 0, 0]), |p| p.remote.ip().to_canonical()),
        away: false,
    });
    let cors = cors_origin(&ctx, request.headers());
    let preflight = request.method() == Method::OPTIONS;

    learn_vpn_name(&ctx, peer.as_ref(), request.headers()).await;

    let mut response = if preflight {
        StatusCode::NO_CONTENT.into_response()
    } else {
        match check(&ctx, peer.as_ref(), &mut request) {
            Ok(()) => next.run(request).await,
            Err(refused) => refused,
        }
    };

    let headers = response.headers_mut();
    if ctx.app.config.cloud && !ctx.app.config.cors_origins.is_empty() {
        headers.append(header::VARY, HeaderValue::from_static("Origin"));
    }
    if let Some(origin) = cors {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.insert(header::ACCESS_CONTROL_ALLOW_CREDENTIALS, HeaderValue::from_static("true"));
        if preflight {
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
            );
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                HeaderValue::from_static("Content-Type, X-Client-Token"),
            );
        }
    }
    harden(&path, &mut response);
    response
}

/// Köpfe, die jede Antwort bekommt.
fn harden(path: &str, response: &mut Response) {
    let headers = response.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'; sandbox"));
    if path.starts_with("/api/") || path == "/settings" {
        headers.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    }
}

fn host_of(headers: &HeaderMap) -> &str {
    headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("")
}

/// Kommt über das VPN ein unbekannter Name, das Programm einmal danach fragen:
/// Nach einem Neustart kennt der Rahmen seinen VPN-Namen noch nicht.
async fn learn_vpn_name(ctx: &Ctx, peer: Option<&Peer>, headers: &HeaderMap) {
    let app = &ctx.app;
    let host = host_of(headers);
    if app.config.cloud || local_host(host, &app.config.allowed_hosts) {
        return;
    }
    let remote = app.remote.clone();
    let name = without_port(host).to_string();
    if over_vpn(ctx, peer) && !remote.knows_host(&name) {
        let _ = blocking(move || remote.learn_names()).await;
    }
}

/// Die Anfrage kam an der VPN-Adresse des Rahmens an.
fn over_vpn(ctx: &Ctx, peer: Option<&Peer>) -> bool {
    peer.is_some_and(|p| ctx.app.remote.over_tunnel(p.local.ip().to_canonical()))
}

fn without_port(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
}

fn check(ctx: &Ctx, peer: Option<&Peer>, request: &mut Request) -> Result<(), Response> {
    let app = &ctx.app;
    let config = &app.config;
    let hotspot = app.device.hotspot_active();
    let at_hotspot =
        hotspot && peer.is_some_and(|p| p.local.ip().to_canonical() == config.hotspot_ip);
    // Dauerbetrieb ohne Heim-WLAN, auch auf Probe: normale Oberfläche mit
    // Anmeldung, nichts von der Einrichtung.
    let own = hotspot && app.device.own_hotspot();
    request.extensions_mut().insert(AtHotspot(at_hotspot));
    request.extensions_mut().insert(OnHotspot(at_hotspot && !own));

    let method = request.method().clone();
    let get = method == Method::GET || method == Method::HEAD;
    let path = request.uri().path();
    let headers = request.headers();
    // Andere Rahmen weisen sich mit ihrem Schlüssel aus, nicht mit Sitzung und Namen.
    // Fragen des Servers kommen nur durch die eigene Verbindung, nie aus dem Netz.
    if path.starts_with("/leitung/") {
        return Err(StatusCode::NOT_FOUND.into_response());
    }
    if path.starts_with("/api/peer/") {
        return crate::frames::admit(hotspot, headers);
    }
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| request.uri().authority().map(|a| a.as_str()))
        .unwrap_or("");

    // 2. Fremde Namen: Schutz vor DNS-Rebinding. Den Namen, den das VPN dem
    // Rahmen gibt, nur für Anfragen, die auch über das VPN kommen.
    let vpn_name = || app.remote.knows_host(without_port(host)) && over_vpn(ctx, peer);
    if !config.cloud && !local_host(host, &config.allowed_hosts) && !vpn_name() {
        return Err(if own {
            // Ohne Umleitung: Sonst hält das Handy den Rahmen für ein Anmelde-WLAN
            // und öffnet ein Fenster, statt nebenher mobile Daten zu nutzen.
            StatusCode::NOT_FOUND.into_response()
        } else if hotspot {
            // Auch die Anmeldefenster der Telefone landen so auf der Seite.
            let to = format!("http://{}/", config.hotspot_ip);
            (StatusCode::FOUND, [(header::LOCATION, to)]).into_response()
        } else {
            ApiError::old(StatusCode::MISDIRECTED_REQUEST, "unknown host").into_response()
        });
    }

    let public = if get {
        matches!(path, "/health" | "/login" | "/favicon.ico" | "/api/auth/status" | "/api/setup/status")
            || path.starts_with("/static/")
    } else {
        method == Method::POST && matches!(path, "/api/auth/login" | "/api/auth/setup" | "/api/auth/reset")
    };
    let setup_on_hotspot = at_hotspot
        && !own
        && (path.starts_with("/api/setup/") || (get && matches!(path, "/" | "/setup")));
    // 6. Der Client ohne Bildschirm: nur diese Endpunkte, nur mit Token.
    let client = matches!(
        (method.as_str(), path),
        ("GET" | "HEAD", "/settings" | "/preview" | "/api/refresh_status" | "/api/frame")
            | ("POST", "/api/client_heartbeat")
    ) && !config.client_token.is_empty()
        && headers
            .get("x-client-token")
            .is_some_and(|t| same(t.as_bytes(), config.client_token.as_bytes()));
    if client {
        return Ok(());
    }

    // Ohne Passwort kein Fernzugriff, auch nicht zum Setzen des Passworts.
    let no_password = app.store.auth_hash().is_none();
    if no_password && !config.cloud && over_vpn(ctx, peer) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "password_first",
            say!(de: "Von unterwegs geht es erst, wenn der Rahmen ein Passwort hat. Lege es zu Hause unter Gerät fest.", en: "Away from home only works once the frame has a password. Set one at home under Settings."),
        )
        .into_response());
    }

    let signed_in = || ctx.sessions.check(headers, app.clock.now(), app.clock.synced());
    let open = public
        || setup_on_hotspot
        || (no_password && !config.manage_device)
        || signed_in();
    if !open {
        return Err(if get && matches!(path, "/" | "/designer" | "/media") {
            (StatusCode::FOUND, [(header::LOCATION, "/login")]).into_response()
        } else {
            ApiError::old(StatusCode::UNAUTHORIZED, "authentication required").into_response()
        });
    }

    // 8. Auch ohne Passwort und bei öffentlichen Endpunkten: Sonst könnte eine
    // fremde Webseite dem neuen Rahmen ein Passwort setzen.
    if !get && !same_origin(headers, host, &config.cors_origins) {
        return Err(ApiError::old(StatusCode::FORBIDDEN, "cross-origin request rejected")
            .into_response());
    }
    // Nach der Herkunftsprüfung: Eine fremde Seite hält den Hotspot nicht offen.
    if at_hotspot && !public && !(get && asked_by_itself(path)) && signed_in() {
        app.device.hotspot_used();
    }
    Ok(())
}

/// Was ein offenes Fenster ohne Zutun abfragt. Zählte das als Benutzung,
/// schaltete der Funk nie ab.
fn asked_by_itself(path: &str) -> bool {
    matches!(
        path,
        "/api/status" | "/api/refresh_status" | "/api/remote" | "/api/panel" | "/api/frames"
            | "/api/device/hotspot" | "/api/device/storage" | "/api/device/update"
            | "/api/thumbs" | "/api/shown.png" | "/preview" | "/settings"
    ) || path.starts_with("/api/setup/")
}

fn same_origin(headers: &HeaderMap, host: &str, listed: &[String]) -> bool {
    match headers.get(header::ORIGIN) {
        Some(origin) => origin.to_str().is_ok_and(|o| {
            ["http://", "https://"]
                .iter()
                .any(|s| o.strip_prefix(s).is_some_and(|rest| rest.eq_ignore_ascii_case(host)))
                || listed.iter().any(|l| l == o)
        }),
        None => matches!(
            headers.get("sec-fetch-site").map(|v| v.as_bytes()),
            None | Some(b"" | b"same-origin" | b"none")
        ),
    }
}

fn cors_origin(ctx: &Ctx, headers: &HeaderMap) -> Option<HeaderValue> {
    let config = &ctx.app.config;
    let origin = headers.get(header::ORIGIN)?;
    (config.cloud && config.cors_origins.iter().any(|o| o.as_bytes() == origin.as_bytes()))
        .then(|| origin.clone())
}

/// IP-Adresse, `localhost`, Name ohne Punkt, lokale Endung oder freigegeben.
pub fn local_host(host: &str, extra: &[String]) -> bool {
    let name = match host.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((ip, port)) => {
                return ip.parse::<std::net::Ipv6Addr>().is_ok() && valid_port(port);
            }
            None => return false,
        },
        None => match host.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
            Some(_) => return false,
            None => host,
        },
    };
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    !name.is_empty()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
        && (name.parse::<IpAddr>().is_ok()
            || !name.contains('.')
            || LOCAL_SUFFIXES.iter().any(|s| name.ends_with(s))
            || extra.iter().any(|e| e.eq_ignore_ascii_case(&name)))
}

fn valid_port(rest: &str) -> bool {
    rest.is_empty()
        || rest.strip_prefix(':').is_some_and(|p| p.bytes().all(|b| b.is_ascii_digit()))
}

/// Vergleich, dessen Dauer nicht vom ersten Unterschied abhängt.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

pub async fn root_page(on: OnHotspot, headers: &HeaderMap) -> Response {
    if on.0 {
        if let Some(a) = assets::find("setup/index.html") {
            return assets::serve(headers, a);
        }
    }
    (StatusCode::FOUND, [(header::LOCATION, "/designer")]).into_response()
}
