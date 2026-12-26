//! Auslieferung der eingebetteten Oberfläche.

use axum::extract::Path;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::http::{cached, file, ApiError, ApiResult};

pub struct Asset {
    pub path: &'static str,
    pub etag: &'static str,
    pub plain: &'static [u8],
    pub gzip: Option<&'static [u8]>,
    /// `'sha256-…'` eingebetteter Skripte und Stile, für die Richtlinie.
    pub scripts: &'static str,
    pub styles: &'static str,
}

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

pub fn find(path: &str) -> Option<&'static Asset> {
    ASSETS.iter().find(|a| a.path == path)
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map_or("", |(_, e)| e) {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Richtlinie für die Oberfläche: nichts von außen, keine Skripte im HTML
/// außer denen, deren Prüfsumme beim Bau feststand (Einrichtungsseite).
pub fn policy(scripts: &str, styles: &str) -> String {
    format!(
        "default-src 'none'; script-src 'self'{scripts}; style-src 'self'{styles}; font-src 'self'; \
         img-src 'self' blob: data:; connect-src 'self'; form-action 'self'; \
         base-uri 'none'; frame-ancestors 'none'"
    )
}

const FOREVER: &str = "public, max-age=31536000, immutable";

pub fn serve(headers: &HeaderMap, asset: &'static Asset) -> Response {
    deliver(headers, asset, false)
}

/// `forever`: Die Adresse nennt die Fassung, der Browser fragt nie wieder.
fn deliver(headers: &HeaderMap, asset: &'static Asset, forever: bool) -> Response {
    let gzip = asset.gzip.filter(|_| accepts_gzip(headers));
    // Beide Fassungen brauchen verschiedene Kennungen.
    let etag = match gzip {
        Some(_) => format!("{}-gz\"", asset.etag.trim_end_matches('"')),
        None => asset.etag.to_string(),
    };
    let mut response = cached(headers, &etag, || {
        let mut response = file(content_type(asset.path), gzip.unwrap_or(asset.plain));
        if gzip.is_some() {
            response
                .headers_mut()
                .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        }
        response
    });
    let h = response.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(if forever { FOREVER } else { "no-cache" }));
    h.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    if asset.path.ends_with(".html") {
        if let Ok(value) = HeaderValue::from_str(&policy(asset.scripts, asset.styles)) {
            h.insert(header::CONTENT_SECURITY_POLICY, value);
        }
    }
    response
}

fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',').any(|part| {
                let mut it = part.split(';').map(str::trim);
                it.next() == Some("gzip") && !it.any(|q| q == "q=0" || q == "q=0.0")
            })
        })
}

pub fn page(headers: &HeaderMap, path: &str) -> ApiResult {
    find(path)
        .map(|a| serve(headers, a))
        .ok_or_else(|| ApiError::old(StatusCode::NOT_FOUND, "not found"))
}

pub async fn static_file(Path(path): Path<String>, headers: HeaderMap) -> Response {
    if let Some((version, rest)) = path.strip_prefix("v-").and_then(|p| p.split_once('/')) {
        // Eine andere Fassung als die eigene gibt es nicht mehr: lieber ein
        // Fehler, bei dem die Oberfläche neu lädt, als ein Gemisch.
        let found = if version == VERSION { find(rest) } else { None };
        return match found {
            Some(asset) => deliver(&headers, asset, true),
            None => ApiError::old(StatusCode::NOT_FOUND, "not found").into_response(),
        };
    }
    page(&headers, &path).unwrap_or_else(IntoResponse::into_response)
}
