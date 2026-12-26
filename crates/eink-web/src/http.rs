//! Fehlerform, begrenztes Lesen von Anfragekörpern und kleine Helfer.

use std::future::poll_fn;
use std::io::Write;
use std::pin::Pin;
use std::time::Duration;

use axum::body::{Body, HttpBody};
use axum::extract::{FromRequest, Multipart, Request};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use eink_core::ports::PortError;
use eink_core::{Store, StoreError, TempUpload};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Map, Value};
use tokio::time::timeout;


pub const MAX_JSON: usize = 2 << 20;
/// So lange darf beim Hochladen nichts ankommen.
const BODY_STALL: Duration = Duration::from_secs(15);

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    body: Map<String, Value>,
}

pub type ApiResult<T = Response> = Result<T, ApiError>;

impl ApiError {
    /// Endpunkte aus der Go-Version: nur `message`.
    pub fn old(status: StatusCode, message: impl Into<String>) -> Self {
        let mut body = Map::new();
        body.insert("message".into(), Value::String(message.into()));
        ApiError { status, body }
    }

    /// Neue Endpunkte: deutsche Meldung und `code`.
    pub fn new(status: StatusCode, code: &str, message: impl Into<String>) -> Self {
        Self::old(status, message).with("code", code)
    }

    pub fn with(mut self, key: &str, value: impl Serialize) -> Self {
        self.body.insert(key.into(), json!(value));
        self
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid", message)
    }

    pub fn missing(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", message)
    }

    pub fn too_large() -> Self {
        Self::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "Die Datei ist zu groß.")
    }

    pub fn internal(what: impl std::fmt::Display) -> Self {
        log::error!("{what}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Das hat nicht geklappt. Bitte versuche es noch einmal.",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        reply(self.status, &self.body)
    }
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::NotFound => Self::missing("Das gibt es nicht mehr."),
            StoreError::BadName => Self::invalid("Dieser Name geht nicht."),
            StoreError::TooLarge => Self::too_large(),
            StoreError::BadImage => Self::new(
                StatusCode::BAD_REQUEST,
                "bad_file",
                "Diese Datei kann der Rahmen nicht lesen.",
            ),
            StoreError::Conflict => Self::new(
                StatusCode::CONFLICT,
                "conflict",
                "Das wurde inzwischen an anderer Stelle geändert.",
            ),
            StoreError::Full => Self::new(
                StatusCode::INSUFFICIENT_STORAGE,
                "no_space",
                "Die Speicherkarte ist voll. Es hat sich nichts geändert. Unter Gerät, Speicher steht, was Platz schafft.",
            ),
            StoreError::Io(why) => Self::internal(why),
        }
    }
}

impl From<PortError> for ApiError {
    fn from(e: PortError) -> Self {
        let status = StatusCode::from_u16(e.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        Self::new(status, e.code, e.message)
    }
}

pub fn reply<T: Serialize + ?Sized>(status: StatusCode, value: &T) -> Response {
    let Ok(body) = serde_json::to_vec(value) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

pub fn ok<T: Serialize + ?Sized>(value: &T) -> ApiResult {
    Ok(reply(StatusCode::OK, value))
}

pub fn message(text: &str) -> ApiResult {
    ok(&json!({ "message": text }))
}

pub fn accepted(text: &str) -> ApiResult {
    Ok(reply(StatusCode::ACCEPTED, &json!({ "message": text })))
}

pub fn file(content_type: &str, bytes: impl Into<Body>) -> Response {
    let mut response = Response::new(bytes.into());
    if let Ok(value) = HeaderValue::from_str(content_type) {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    response
}

/// Ob der Client diese Fassung schon hat.
pub fn has_etag(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim().trim_start_matches("W/") == etag || t.trim() == "*"))
}

/// Antwort mit `ETag`, bei Übereinstimmung 304 ohne Inhalt.
pub fn cached(headers: &HeaderMap, etag: &str, make: impl FnOnce() -> Response) -> Response {
    let mut response = if has_etag(headers, etag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        make()
    };
    if let Ok(value) = HeaderValue::from_str(etag) {
        response.headers_mut().insert(header::ETAG, value);
    }
    response
}

/// Blockierendes (Karte, bcrypt, Netz) abseits des Web-Fadens.
pub async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f).await.map_err(ApiError::internal)
}

fn stalled() -> ApiError {
    ApiError::new(StatusCode::REQUEST_TIMEOUT, "timeout", "Die Übertragung ist stehen geblieben.")
}

fn broken() -> ApiError {
    ApiError::old(StatusCode::BAD_REQUEST, "invalid request body")
}

/// Liest den Körper, ohne mehr als `limit` Bytes zu behalten.
pub async fn read_body(request: Request, limit: usize) -> ApiResult<Vec<u8>> {
    let declared = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
    if declared.is_some_and(|n| n > limit as u64) {
        return Err(ApiError::too_large());
    }
    let mut body = request.into_body();
    let mut out = Vec::new();
    loop {
        let frame = timeout(BODY_STALL, poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)))
            .await
            .map_err(|_| stalled())?;
        let Some(frame) = frame else { return Ok(out) };
        if let Ok(data) = frame.map_err(|_| broken())?.into_data() {
            if out.len() + data.len() > limit {
                return Err(ApiError::too_large());
            }
            out.extend_from_slice(&data);
        }
    }
}

/// JSON-Körper bis [`MAX_JSON`].
pub struct Json<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for Json<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, _: &S) -> ApiResult<Self> {
        let bytes = read_body(request, MAX_JSON).await?;
        serde_json::from_slice(&bytes).map(Json).map_err(|_| broken())
    }
}

pub async fn multipart(request: Request) -> ApiResult<Multipart> {
    Multipart::from_request(request, &())
        .await
        .map_err(|_| ApiError::old(StatusCode::BAD_REQUEST, "No file provided"))
}

pub type Field<'a> = axum::extract::multipart::Field<'a>;

pub async fn next_field(form: &mut Multipart) -> ApiResult<Option<Field<'_>>> {
    timeout(BODY_STALL, form.next_field()).await.map_err(|_| stalled())?.map_err(part_error)
}

pub async fn next_chunk(field: &mut Field<'_>) -> ApiResult<Option<axum::body::Bytes>> {
    timeout(BODY_STALL, field.chunk()).await.map_err(|_| stalled())?.map_err(part_error)
}

/// Inhalt eines Formularteils, höchstens `limit` Bytes.
pub async fn read_field(field: &mut Field<'_>, limit: usize) -> ApiResult<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(chunk) = next_chunk(field).await? {
        if out.len() + chunk.len() > limit {
            return Err(ApiError::too_large());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Wie [`read_field`], schreibt aber auf die Karte, Stück für Stück.
pub async fn save_field(
    store: &Store,
    field: &mut Field<'_>,
    limit: usize,
) -> ApiResult<TempUpload> {
    let owner = store.clone();
    let mut upload = blocking(move || owner.temp_upload()).await??;
    let mut size = 0;
    while let Some(chunk) = next_chunk(field).await? {
        size += chunk.len();
        if size > limit {
            return Err(ApiError::too_large());
        }
        upload = blocking(move || {
            upload.file.write_all(&chunk).map(|()| upload)
        })
        .await?
        .map_err(StoreError::from)?;
    }
    Ok(upload)
}

fn part_error(e: axum::extract::multipart::MultipartError) -> ApiError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::too_large()
    } else {
        broken()
    }
}
