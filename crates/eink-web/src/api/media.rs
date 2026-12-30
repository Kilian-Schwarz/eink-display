use eink_core::say;
use std::sync::Arc;

use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use eink_core::{
    rotated_png, Added, Change, Design, FontMeta, Frame, ImageMeta, Look, PanelMode, PropsExt, Store, StoreError, TempUpload};
use serde::Deserialize;
use serde_json::{json, Value};

use super::Ctx;
use crate::http::{
    blocking, cached, file, has_etag, message, multipart, next_field, ok, read_field, save_field, ApiError,
    ApiResult, Field,
};

pub const MAX_IMAGE: usize = 10 << 20;
const MAX_FONT: usize = 5 << 20;
/// Wie bei einem Kalender aus dem Netz.
const MAX_CALENDAR: usize = 4 << 20;

fn missing(e: StoreError, what: &str) -> ApiError {
    match e {
        StoreError::NotFound => ApiError::old(StatusCode::NOT_FOUND, what),
        StoreError::BadName => ApiError::old(StatusCode::BAD_REQUEST, "Invalid filename"),
        other => other.into(),
    }
}

#[derive(Default, Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    pub sort: String,
    #[serde(default)]
    pub search: String,
    #[serde(default)]
    pub page: String,
    #[serde(default)]
    pub limit: String,
}

/// Sortiert wie die Go-Version und schneidet die gewünschte Seite aus.
pub fn page_of(mut images: Vec<ImageMeta>, q: &ListQuery) -> (Vec<ImageMeta>, usize, usize, usize) {
    let name = |m: &ImageMeta| m.filename.to_lowercase();
    match q.sort.as_str() {
        "date_asc" => images.sort_by_key(|m| m.uploaded_at),
        "name_asc" => images.sort_by_key(name),
        "name_desc" => images.sort_by_key(|m| std::cmp::Reverse(name(m))),
        "size_desc" => images.sort_by_key(|m| std::cmp::Reverse(m.size)),
        "size_asc" => images.sort_by_key(|m| m.size),
        "width_desc" => images.sort_by_key(|m| std::cmp::Reverse(m.width)),
        _ => images.sort_by_key(|m| std::cmp::Reverse(m.uploaded_at)),
    }
    let page = q.page.parse().ok().filter(|&p| p > 0).unwrap_or(1usize);
    let limit = q.limit.parse().ok().filter(|&l| l > 0).unwrap_or(20usize).min(500);
    let total = images.len();
    let images = images.into_iter().skip((page - 1).saturating_mul(limit)).take(limit).collect();
    (images, total, page, limit)
}

pub async fn images(State(ctx): State<Ctx>, Query(q): Query<ListQuery>) -> ApiResult {
    let needle = q.search.to_lowercase();
    let mut images = ctx.write(|s| Ok(s.images())).await?;
    images.retain(|m| {
        m.filename.to_lowercase().contains(&needle)
            || m.original_name.to_lowercase().contains(&needle)
    });
    let (images, total, page, limit) = page_of(images, &q);
    ok(&json!({ "images": images, "total": total, "page": page, "limit": limit }))
}

/// Datei über den Pfad aus dem `Store` ausliefern.
async fn send(
    ctx: &Ctx,
    headers: HeaderMap,
    content_type: &'static str,
    path: impl FnOnce(&Store) -> Result<std::path::PathBuf, StoreError> + Send + 'static,
    what: &'static str,
    cache: &'static str,
) -> ApiResult {
    let store = ctx.app.store.clone();
    let (etag, bytes) = blocking(move || {
        let path = path(&store)?;
        let meta = std::fs::metadata(&path)?;
        let changed = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        Ok::<_, StoreError>((format!("\"{changed:x}-{:x}\"", meta.len()), std::fs::read(path)?))
    })
    .await?
    .map_err(|e| match e {
        // Auch ein ungültiger Name ist hier schlicht nicht vorhanden.
        StoreError::NotFound | StoreError::BadName => ApiError::old(StatusCode::NOT_FOUND, what),
        other => other.into(),
    })?;
    // Bei Bildern zählt der Inhalt: Ein nachträglich gepacktes PNG kann jetzt
    // ein JPEG sein und heißt trotzdem noch wie vorher.
    let content_type = match (content_type, bytes.first()) {
        ("image/png" | "image/jpeg", Some(0xff)) => "image/jpeg",
        ("image/png" | "image/jpeg", Some(0x89)) => "image/png",
        (other, _) => other,
    };
    let mut response = cached(&headers, &etag, || file(content_type, bytes));
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    Ok(response)
}

fn extension(name: &str) -> String {
    name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

/// Ersatz für ein Foto, das sich nicht lesen lässt: Rahmen mit Bergen, quer
/// durchgestrichen.
fn unreadable() -> Vec<u8> {
    let (w, h) = (300i32, 200i32);
    let mut f = Frame::filled(w as u32, h as u32, PanelMode::Gray4, 3);
    for (i, p) in f.pixels.iter_mut().enumerate() {
        let (x, y) = (i as i32 % w - w / 2, i as i32 / w - h / 2);
        let inside = x.abs() <= 60 && y.abs() <= 42;
        let edge = inside && (x.abs() > 56 || y.abs() > 38);
        let hills = inside && (y > 34 - (30 - (x + 18).abs()).max(0) || y > 34 - (44 - (x - 24).abs() * 2).max(0));
        let sun = (x + 32).pow(2) + (y + 18).pow(2) <= 49;
        let slash = (x + y).abs() <= 4 && x.abs() <= 74;
        let gap = (x + y).abs() <= 9 && x.abs() <= 78;
        *p = if slash { 1 } else if gap { 3 } else if edge || hills || sun { 2 } else { 3 };
    }
    f.to_png(Look::Nominal)
}

#[derive(Default, Deserialize)]
pub struct Turned {
    #[serde(default)]
    r: Option<String>,
}

/// Endet der Name auf die Prüfsumme des Inhalts, wie `Store::add_image` ihn vergibt (`-1a2b3c4d.jpg`, bei Gleichstand `-1a2b3c4d-2.jpg`)?
fn names_its_content(name: &str) -> bool {
    let stem = name.rsplit_once('.').map_or("", |(s, _)| s);
    let sum = |s: &str| s.rsplit_once('-').is_some_and(|(_, h)| h.len() == 8 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    sum(stem) || stem.rsplit_once('-').is_some_and(|(s, n)| !n.is_empty() && n.len() < 8 && n.bytes().all(|b| b.is_ascii_digit()) && sum(s))
}

/// Vorschaubild, so gedreht wie in `PhotoExtra.rotate` eingestellt. Nennt die Adresse Inhalt und Drehung, fragt der Browser nie wieder nach.
pub async fn thumb(
    State(ctx): State<Ctx>,
    Path(name): Path<String>,
    Query(turned): Query<Turned>,
    headers: HeaderMap,
) -> ApiResult {
    let store = ctx.app.store.clone();
    let known = name.clone();
    if blocking({ let s = store.clone(); move || s.thumb_path(&known) }).await?.is_err() {
        // Fehlt es, entsteht es jetzt; nie zwei Dekodierläufe zugleich.
        let _turn = ctx.decoding.acquire().await.map_err(ApiError::internal)?;
        let (s, n) = (store.clone(), name.clone());
        if let Err(StoreError::BadImage) = blocking(move || s.make_thumb(&n)).await? {
            return Ok(cached(&headers, "\"unlesbar\"", || file("image/png", unreadable())));
        }
    }
    let lasting = names_its_content(&name);
    let (etag, path, rotate) = blocking(move || {
        let path = store.thumb_path(&name)?;
        let book = store.photos();
        let rotate = book
            .photos
            .get(&name)
            .or_else(|| book.trash.iter().find(|t| t.name == name).map(|t| &t.extra))
            .map_or(0, |e| e.rotate);
        let meta = std::fs::metadata(&path)?;
        let changed = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let etag = format!("\"{changed:x}-{:x}-{rotate}\"", meta.len());
        Ok::<_, StoreError>((etag, path, rotate))
    })
    .await?
    .map_err(|e| match e {
        StoreError::NotFound | StoreError::BadName => {
            ApiError::old(StatusCode::NOT_FOUND, "Thumbnail not found")
        }
        other => other.into(),
    })?;
    let bytes = if has_etag(&headers, &etag) {
        Vec::new()
    } else {
        blocking(move || {
            let bytes = std::fs::read(path)?;
            Ok::<_, StoreError>(match rotate {
                0 => bytes,
                degrees => rotated_png(&bytes, degrees).unwrap_or(bytes),
            })
        })
        .await??
    };
    let mut response = cached(&headers, &etag, || file("image/png", bytes));
    // Ohne `r`, oder wenn es nicht stimmt, bleibt die Adresse nach dem Drehen gleich: jedes Mal nachfragen.
    let exact = lasting && turned.r.is_some_and(|r| r == rotate.to_string());
    let keep = if exact { "private, max-age=31536000, immutable" } else { "private, no-cache" };
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(keep));
    Ok(response)
}

pub async fn image(
    State(ctx): State<Ctx>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> ApiResult {
    let kind = if extension(&name) == "png" { "image/png" } else { "image/jpeg" };
    send(&ctx, headers, kind, move |s| s.image_path(&name), "File not found!", "private, no-cache")
        .await
}

pub async fn font(
    State(ctx): State<Ctx>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> ApiResult {
    let kind = if extension(&name) == "otf" { "font/otf" } else { "font/ttf" };
    send(&ctx, headers, kind, move |s| s.font_path(&name), "Font not found", "private, no-cache")
        .await
}

/// Sucht das Feld `file`; `check` sieht den Namen vorab. `read` holt den Inhalt.
async fn upload_file<T>(
    request: Request,
    check: impl Fn(&str) -> bool,
    wrong: &str,
    read: impl AsyncFnOnce(&mut Field<'_>) -> ApiResult<T>,
) -> ApiResult<(String, T)> {
    let mut form = multipart(request).await?;
    let mut others = 0;
    while let Some(mut field) = next_field(&mut form).await? {
        if field.name() != Some("file") {
            others += 1;
            if others > 8 {
                break;
            }
            read_field(&mut field, 4096).await?;
            continue;
        }
        let name = field.file_name().unwrap_or_default().to_string();
        if !check(&extension(&name)) {
            return Err(ApiError::old(StatusCode::BAD_REQUEST, wrong));
        }
        let content = read(&mut field).await?;
        return Ok((name, content));
    }
    Err(ApiError::old(StatusCode::BAD_REQUEST, "No file provided"))
}

/// Prüft und speichert ein Bild; nie zwei Dekodierläufe zugleich.
pub async fn add_image(ctx: &Ctx, name: String, upload: TempUpload) -> ApiResult<Added> {
    let _turn = ctx.decoding.acquire().await.map_err(ApiError::internal)?;
    let now = ctx.now();
    ctx.write(move |s| s.add_image_file(&name, &upload.path, now)).await
}

pub async fn upload_image(State(ctx): State<Ctx>, request: Request) -> ApiResult {
    let _slot = ctx.uploads.acquire().await.map_err(ApiError::internal)?;
    let too_large = || ApiError::old(StatusCode::BAD_REQUEST, "File too large (max 10MB)");
    let store = ctx.app.store.clone();
    let (name, upload) = upload_file(
        request,
        |e| matches!(e, "png" | "jpg" | "jpeg"),
        "Invalid file type. Allowed: png, jpg, jpeg",
        async |field| save_field(&store, field, MAX_IMAGE).await,
    )
    .await
    .map_err(|e| if e.status == StatusCode::PAYLOAD_TOO_LARGE { too_large() } else { e })?;
    let meta = add_image(&ctx, name, upload).await.map_err(|e| {
        if e.status == StatusCode::PAYLOAD_TOO_LARGE {
            too_large()
        } else {
            e
        }
    })?
    .meta;
    ctx.changed(Change::Photos);
    ok(&json!({
        "message": "Image uploaded successfully",
        "filename": meta.filename,
        "meta": meta,
    }))
}

/// In den Papierkorb; endgültig löscht nur `POST /api/trash/erase`.
pub async fn delete_image(State(ctx): State<Ctx>, Path(name): Path<String>) -> ApiResult {
    let now = ctx.now();
    let store = ctx.app.store.clone();
    blocking(move || store.trash_image(&name, now))
        .await?
        .map_err(|e| missing(e, "Image not found"))?;
    ctx.changed(Change::Photos);
    message("Image deleted")
}

#[derive(Deserialize)]
pub struct FontQuery {
    #[serde(default)]
    search: String,
}

pub async fn fonts(State(ctx): State<Ctx>, Query(q): Query<FontQuery>) -> ApiResult {
    let needle = q.search.to_lowercase();
    let store = ctx.app.store.clone();
    let fonts = blocking(move || {
        let designs: Vec<_> =
            store.designs().iter().filter_map(|c| store.design(&c.id).ok()).collect();
        let mut fonts = store.fonts();
        fonts.retain(|f| {
            f.filename.to_lowercase().contains(&needle)
                || f.original_name.to_lowercase().contains(&needle)
        });
        fonts.iter().map(|f| font_entry(&store, f, &designs)).collect::<Vec<_>>()
    })
    .await?;
    ok(&json!({ "fonts": fonts }))
}

/// Angaben zur Schrift, dazu die Seiten, die sie benutzen, und fehlende
/// deutsche Zeichen.
fn font_entry(store: &Store, f: &FontMeta, designs: &[Arc<Design>]) -> Value {
    let stem = f.filename.rsplit_once('.').map_or(f.filename.as_str(), |(s, _)| s);
    let used_by: Vec<Value> = designs
        .iter()
        .filter(|d| {
            d.elements.iter().any(|e| {
                // Wie der Renderer: mit oder ohne Endung.
                let name = e.properties.str_or("fontFamily", "");
                name == f.filename.as_str() || name == stem
            })
        })
        .map(|d| json!({ "id": d.id, "name": d.name }))
        .collect();
    let gaps = store.font_path(&f.filename).ok().and_then(|p| std::fs::read(p).ok());
    let mut out = json!(f);
    out["used_by"] = json!(used_by);
    out["missing"] = json!(gaps.and_then(|b| eink_render::font_gaps(&b)));
    out
}

/// Kalenderdatei der Müllabfuhr. Antwort sind Tage und Tonnen, die Datei
/// selbst behält der Rahmen nicht.
pub async fn read_pickups(State(ctx): State<Ctx>, request: Request) -> ApiResult {
    let _slot = ctx.uploads.acquire().await.map_err(ApiError::internal)?;
    let read = async |field: &mut Field<'_>| read_field(field, MAX_CALENDAR).await;
    let (_, bytes) = upload_file(request, |_| true, "", read).await.map_err(|e| match e.status {
        StatusCode::PAYLOAD_TOO_LARGE => ApiError::new(e.status, "too_large", say!(de: "Die Datei ist zu groß für einen Müllkalender.", en: "The file is too large for a trash calendar.")),
        _ => e,
    })?;
    let lookup = ctx.app.lookup.clone();
    let list = blocking(move || lookup.read_pickups(&bytes)).await??;
    ok(&json!({ "pickups": list }))
}

pub async fn upload_font(State(ctx): State<Ctx>, request: Request) -> ApiResult {
    let _slot = ctx.uploads.acquire().await.map_err(ApiError::internal)?;
    let (name, bytes) = upload_file(
        request,
        |e| matches!(e, "ttf" | "otf"),
        "Invalid file type. Allowed: ttf, otf",
        async |field| read_field(field, MAX_FONT).await,
    )
    .await
    .map_err(|e| {
        if e.status == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::old(StatusCode::BAD_REQUEST, "File too large (max 5MB)")
        } else {
            e
        }
    })?;
    // Der Name ist fremd: nur der letzte Teil, ohne Steuerzeichen.
    let name: String = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}'))
        .collect();
    let bytes = Arc::new(bytes);
    let probe = bytes.clone();
    let missing = {
        let _turn = ctx.decoding.acquire().await.map_err(ApiError::internal)?;
        blocking(move || eink_render::check_font(probe))
            .await?
            .map_err(|why| ApiError::new(StatusCode::BAD_REQUEST, "bad_font", why))?
    };
    let now = ctx.now();
    let store = ctx.app.store.clone();
    let meta = blocking(move || store.add_font(&name, &bytes, now))
        .await?
        .map_err(|e| match e {
            StoreError::BadImage => ApiError::old(StatusCode::BAD_REQUEST, "Invalid font file"),
            other => other.into(),
        })?;
    ctx.changed(Change::All);
    ok(&json!({ "message": "Font uploaded successfully", "filename": meta.filename, "missing": missing }))
}

pub async fn delete_font(State(ctx): State<Ctx>, Path(name): Path<String>) -> ApiResult {
    let store = ctx.app.store.clone();
    blocking(move || store.delete_font(&name))
        .await?
        .map_err(|e| missing(e, "Font not found"))?;
    ctx.changed(Change::All);
    message("Font deleted")
}
