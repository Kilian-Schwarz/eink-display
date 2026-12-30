//! Auslieferung der eingebetteten Oberfläche.

use std::io::{self, Read};
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes};
use axum::extract::Path;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use eink_tunnel::sprache::{self, Lang};
use flate2::bufread::GzDecoder;
use http_body::{Body as HttpBody, Frame, SizeHint};

use crate::http::{cached, file, ApiError, ApiResult};

pub struct Asset {
    pub path: &'static str,
    pub etag: &'static str,
    /// Länge des ungepackten Inhalts.
    pub size: usize,
    pub content: Content,
    /// `'sha256-…'` eingebetteter Skripte und Stile, für die Richtlinie.
    pub scripts: &'static str,
    pub styles: &'static str,
}

/// Jede Datei steckt nur einmal im Programm, gepackt, wenn das kleiner ist.
#[derive(Clone, Copy)]
pub enum Content {
    Plain(&'static [u8]),
    Gzip(&'static [u8]),
}

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

/// So viel wird auf einmal entpackt. hyper hält je Verbindung höchstens 16
/// solche Stücke vor, dazu kommen rund 45 KB für den Entpacker.
const CHUNK: usize = 8 << 10;

/// Für Browser ohne gzip: entpackt beim Senden Stück für Stück, damit nie eine
/// ganze Datei im Speicher liegt.
struct Unpacked {
    from: GzDecoder<&'static [u8]>,
    left: usize,
}

impl HttpBody for Unpacked {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<io::Result<Frame<Bytes>>>> {
        if self.left == 0 {
            return Poll::Ready(None);
        }
        let mut chunk = vec![0; self.left.min(CHUNK)];
        Poll::Ready(Some(self.from.read_exact(&mut chunk).map(|()| {
            self.left -= chunk.len();
            Frame::data(chunk.into())
        })))
    }

    fn is_end_stream(&self) -> bool {
        self.left == 0
    }

    /// Genau, damit die Antwort wie bisher eine Länge nennt, auch bei HEAD.
    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.left as u64)
    }
}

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
         img-src 'self' blob: data:; connect-src 'self'; manifest-src 'self'; form-action 'self'; \
         base-uri 'none'; frame-ancestors 'none'"
    )
}

const FOREVER: &str = "public, max-age=31536000, immutable";

pub fn serve(headers: &HeaderMap, asset: &'static Asset) -> Response {
    deliver(headers, asset, false)
}

/// `forever`: Die Adresse nennt die Fassung, der Browser fragt nie wieder.
fn deliver(headers: &HeaderMap, asset: &'static Asset, forever: bool) -> Response {
    let packed = matches!(asset.content, Content::Gzip(_)) && accepts_gzip(headers);
    // Beide Fassungen brauchen verschiedene Kennungen.
    let etag = if packed {
        format!("{}-gz\"", asset.etag.trim_end_matches('"'))
    } else {
        asset.etag.to_string()
    };
    let mut response = cached(headers, &etag, || {
        let body = match asset.content {
            Content::Gzip(data) if !packed => {
                Body::new(Unpacked { from: GzDecoder::new(data), left: asset.size })
            }
            Content::Plain(data) | Content::Gzip(data) => data.into(),
        };
        let mut response = file(content_type(asset.path), body);
        if packed {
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

/// `index` or `login` in the language of the browser. `display` is the language
/// of the frame: it decides which one brings the German texts.
pub fn start(headers: &HeaderMap, name: &str, display: Lang) -> ApiResult {
    let value = |n| headers.get(n).and_then(|v: &HeaderValue| v.to_str().ok()).unwrap_or("");
    let cookies = value(header::COOKIE);
    let lang = sprache::choose(cookies, value(header::ACCEPT_LANGUAGE)).code();
    let frame = if name == "index" && display == Lang::En { "-en" } else { "" };
    let mut response = page(headers, &format!("{name}.{lang}{frame}.html"))?;
    let h = response.headers_mut();
    h.insert(header::VARY, HeaderValue::from_static("Accept-Encoding, Accept-Language, Cookie"));
    if let Some(value) = sprache::chosen(cookies).and_then(|l| sprache::cookie(l, false).parse().ok()) {
        h.append(header::SET_COOKIE, value);
    }
    Ok(response)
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
