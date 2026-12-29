use eink_core::say;
use std::collections::BTreeSet;

use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode};
use eink_core::{
    Added, AdjustProps, Album, Canvas, Change, Design, Element, Focus, Frame, ImageMeta,
    Look, PageRef, PhotoBook, PhotoExtra, PhotoFit, Show, Store, StoreError, TempUpload, ALBUM_ALL,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::media::{add_image, page_of, ListQuery, MAX_IMAGE};
use super::{designs::used_by, png, screen, Ctx};
use crate::http::{
    blocking, cached, file, message, multipart, next_field, ok, read_field, save_field, ApiError,
    ApiResult, Json,
};

fn gone() -> ApiError {
    ApiError::missing(say!(de: "Dieses Foto gibt es nicht mehr.", en: "This photo no longer exists."))
}

fn no_album() -> ApiError {
    ApiError::missing(say!(de: "Dieses Album gibt es nicht mehr.", en: "This album no longer exists."))
}

#[derive(Serialize)]
struct Photo {
    #[serde(flatten)]
    meta: ImageMeta,
    #[serde(flatten)]
    extra: PhotoExtra,
    albums: Vec<String>,
}

fn photo(book: &PhotoBook, meta: ImageMeta) -> Photo {
    let extra = book.photos.get(&meta.filename).cloned().unwrap_or_default();
    let albums = book
        .albums
        .iter()
        .filter(|a| a.photos.contains(&meta.filename))
        .map(|a| a.id.clone())
        .collect();
    Photo { meta, extra, albums }
}

fn find(store: &Store, name: &str) -> Option<ImageMeta> {
    store.images().into_iter().find(|m| m.filename == name)
}

#[derive(Default, Deserialize)]
pub struct Filter {
    #[serde(default)]
    album: String,
    #[serde(default)]
    hidden: String,
    #[serde(default)]
    sort: String,
    #[serde(default)]
    search: String,
    #[serde(default)]
    page: String,
    #[serde(default)]
    limit: String,
}

pub async fn list(State(ctx): State<Ctx>, Query(q): Query<Filter>) -> ApiResult {
    let store = ctx.app.store.clone();
    let (images, book, bundled_missing) =
        blocking(move || (store.images(), store.photos(), store.bundled_missing())).await?;
    let own = images.iter().filter(|m| !eink_core::is_bundled(&m.filename)).count();
    let album: Option<BTreeSet<&String>> = match q.album.as_str() {
        "" | ALBUM_ALL => None,
        id => Some(
            book.albums.iter().find(|a| a.id == id).ok_or_else(no_album)?.photos.iter().collect(),
        ),
    };
    let needle = q.search.to_lowercase();
    let images = images
        .into_iter()
        .filter(|m| {
            let extra = book.photos.get(&m.filename);
            let hidden = extra.is_some_and(|e| e.hidden);
            let (title, caption) =
                extra.map_or(("", ""), |e| (e.title.as_str(), e.caption.as_str()));
            album.as_ref().is_none_or(|a| a.contains(&m.filename))
                && match q.hidden.as_str() {
                    "true" | "1" => hidden,
                    "false" | "0" => !hidden,
                    _ => true,
                }
                && [m.filename.as_str(), m.original_name.as_str(), title, caption]
                    .iter()
                    .any(|t| t.to_lowercase().contains(&needle))
        })
        .collect();
    let order = ListQuery { sort: q.sort, search: String::new(), page: q.page, limit: q.limit };
    let (images, total, page, limit) = page_of(images, &order);
    let photos: Vec<Photo> = images.into_iter().map(|m| photo(&book, m)).collect();
    ok(&json!({
        "photos": photos, "total": total, "page": page, "limit": limit,
        "own": own, "bundled_missing": bundled_missing,
    }))
}

/// Adds the shipped pictures that are not there (again).
pub async fn add_bundled(State(ctx): State<Ctx>) -> ApiResult {
    let now = ctx.now();
    let added = ctx.write(move |s| s.add_bundled(now)).await?;
    ctx.changed(Change::Photos);
    ok(&json!({ "added": added }))
}

struct Upload {
    name: String,
    file: TempUpload,
    taken_at: Option<jiff::Timestamp>,
    album: Option<String>,
}

async fn read_upload(store: &Store, request: Request) -> ApiResult<Upload> {
    let mut form = multipart(request).await?;
    let (mut file, mut taken_at, mut album) = (None, None, None);
    let mut fields = 0;
    while let Some(mut field) = next_field(&mut form).await? {
        fields += 1;
        if fields > 8 {
            return Err(ApiError::invalid(say!(de: "Zu viele Angaben.", en: "Too many details.")));
        }
        match field.name().unwrap_or_default() {
            "file" => {
                if file.is_some() {
                    return Err(ApiError::invalid(say!(de: "Bitte ein Bild je Anfrage.", en: "Please send one picture per request.")));
                }
                let name = field.file_name().unwrap_or_default().to_string();
                file = Some((name, save_field(store, &mut field, MAX_IMAGE).await?));
            }
            "taken_at" => {
                // Ein unlesbares Datum soll das Foto nicht aufhalten.
                let text = read_field(&mut field, 64).await?;
                taken_at = std::str::from_utf8(&text).ok().and_then(|t| t.parse().ok());
            }
            "album" => {
                let text = String::from_utf8(read_field(&mut field, 128).await?)
                    .map_err(|_| ApiError::invalid(say!(de: "Unbekanntes Album.", en: "Unknown album.")))?;
                album = Some(text).filter(|t| !t.is_empty() && t != ALBUM_ALL);
            }
            _ => drop(read_field(&mut field, 4096).await?),
        }
    }
    let (name, file) = file.ok_or_else(|| ApiError::invalid(say!(de: "Es kam kein Bild an.", en: "No picture arrived.")))?;
    Ok(Upload { name, file, taken_at, album })
}

pub async fn upload(State(ctx): State<Ctx>, request: Request) -> ApiResult {
    let _slot = ctx.uploads.acquire().await.map_err(ApiError::internal)?;
    let Upload { name, file, taken_at, album } = read_upload(&ctx.app.store, request).await?;
    if let Some(id) = &album {
        if !ctx.app.store.photos().albums.iter().any(|a| &a.id == id) {
            return Err(no_album());
        }
    }
    let added = add_image(&ctx, name, file).await?;
    let warnings = warnings(&added);
    let duplicate_of = added.duplicate_of;
    let meta = added.meta;
    let filename = meta.filename.clone();
    let extra = if taken_at.is_some() || album.is_some() {
        let (filename, album) = (filename.clone(), album.clone());
        ctx.write(move |s| {
            let book = s.edit_photos(|b| {
                if taken_at.is_some() {
                    b.photos.entry(filename.clone()).or_default().taken_at = taken_at;
                }
                if let Some(a) = b.albums.iter_mut().find(|a| Some(&a.id) == album.as_ref()) {
                    a.photos.push(filename.clone());
                }
            })?;
            Ok(book.photos.get(&filename).cloned().unwrap_or_default())
        })
        .await?
    } else {
        ctx.app.store.photos().photos.remove(&filename).unwrap_or_default()
    };
    ctx.changed(Change::Photos);
    ok(&json!({
        "filename": filename,
        "meta": meta,
        "extra": extra,
        "warnings": warnings,
        "duplicate_of": duplicate_of,
    }))
}

/// Hinweise, die das Hochladen nicht verhindern.
fn warnings(a: &Added) -> Vec<&'static str> {
    [
        (a.dark, "dark"),
        (a.meta.width < 800 && a.meta.height < 480, "small"),
        (a.duplicate_of.is_some(), "duplicate"),
    ]
    .into_iter()
    .filter_map(|(yes, code)| yes.then_some(code))
    .collect()
}

/// Übernimmt nur die genannten Felder.
fn merged(old: &PhotoExtra, patch: &Map<String, Value>) -> ApiResult<PhotoExtra> {
    let bad = || ApiError::invalid(say!(de: "Diese Angaben passen nicht.", en: "These details don’t work."));
    let Value::Object(mut all) = serde_json::to_value(old).map_err(ApiError::internal)? else {
        return Err(bad());
    };
    // Vorgaben werden nicht mitgeschrieben.
    all.entry("title").or_insert_with(|| "".into());
    all.entry("no_memory").or_insert(false.into());
    for (key, value) in patch {
        if !all.contains_key(key) {
            return Err(bad());
        }
        all.insert(key.clone(), value.clone());
    }
    let new: PhotoExtra = serde_json::from_value(Value::Object(all)).map_err(|_| bad())?;
    let inside = |Focus { x, y }| (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y);
    let sane = |a: AdjustProps| a.lift <= 100;
    if new.focus.is_some_and(|f| !inside(f))
        || new.adjust.is_some_and(|a| !sane(a))
        || new.caption.len() > 500
        || new.title.len() > 500
        || !matches!(new.rotate, 0 | 90 | 180 | 270)
    {
        return Err(bad());
    }
    Ok(new)
}

pub async fn change(
    State(ctx): State<Ctx>,
    Path(name): Path<String>,
    Json(patch): Json<Map<String, Value>>,
) -> ApiResult {
    ctx.app.store.image_path(&name).map_err(|_| gone())?;
    let target = name.clone();
    let (book, meta) = ctx
        .write(move |s| {
            // Erst unter der Schreibsperre einfügen: Zwei Handys zugleich nähmen sich sonst Änderungen weg.
            let book = s.try_edit_photos(|b| {
                let old = b.photos.get(&target).cloned().unwrap_or_default();
                merged(&old, &patch).map(|new| drop(b.photos.insert(target.clone(), new)))
            })?;
            Ok(match book {
                Ok(book) => Ok((book, find(s, &target).ok_or(StoreError::NotFound)?)),
                Err(e) => Err(e),
            })
        })
        .await??;
    ctx.changed(Change::Photos);
    ok(&photo(&book, meta))
}

#[derive(Deserialize)]
pub struct Bulk {
    names: Vec<String>,
    action: String,
    #[serde(default)]
    album: Option<String>,
}

pub async fn bulk(State(ctx): State<Ctx>, Json(body): Json<Bulk>) -> ApiResult {
    if body.names.len() > 1000 {
        return Err(ApiError::invalid(say!(de: "Bitte höchstens 1.000 Fotos auf einmal.", en: "Please no more than 1,000 photos at once.")));
    }
    let action = body.action.as_str();
    if !matches!(action, "hide" | "show" | "trash" | "add_album" | "remove_album") {
        return Err(ApiError::invalid(say!(de: "Unbekannte Aktion.", en: "Unknown action.")));
    }
    if action.ends_with("_album") {
        let book = ctx.app.store.photos();
        if !book.albums.iter().any(|a| Some(&a.id) == body.album.as_ref()) {
            return Err(no_album());
        }
    }
    let now = ctx.now();
    let (done, failed) = ctx
        .write(move |s| {
            let (mut done, mut failed) = (Vec::new(), Vec::new());
            let mut fail = |name: &str, message: eink_core::Say| {
                failed.push(json!({ "name": name, "message": message }));
            };
            for name in &body.names {
                if s.image_path(name).is_err() {
                    fail(name, say!(de: "Dieses Foto gibt es nicht mehr.", en: "This photo no longer exists."));
                } else if body.action != "trash" || s.trash_image(name, now).is_ok() {
                    done.push(name.clone());
                } else {
                    fail(name, say!(de: "Das Löschen hat nicht geklappt.", en: "Deleting didn’t work."));
                }
            }
            if body.action != "trash" && !done.is_empty() {
                s.edit_photos(|b| {
                    if body.action == "hide" || body.action == "show" {
                        for name in &done {
                            b.photos.entry(name.clone()).or_default().hidden = body.action == "hide";
                        }
                    } else if let Some(a) =
                        b.albums.iter_mut().find(|a| Some(&a.id) == body.album.as_ref())
                    {
                        if body.action == "add_album" {
                            a.photos.extend(done.iter().cloned());
                        } else {
                            a.photos.retain(|p| !done.contains(p));
                        }
                    }
                })?;
            }
            Ok((done, failed))
        })
        .await?;
    if !done.is_empty() {
        ctx.changed(Change::Photos);
    }
    ok(&json!({ "ok": done, "failed": failed }))
}

#[derive(Deserialize)]
pub struct Size {
    w: Option<u32>,
    h: Option<u32>,
}

/// Panelbild eines Fotos, für eine Box von `w` × `h` oder bildfüllend.
pub async fn panel(
    State(ctx): State<Ctx>,
    Path(name): Path<String>,
    Query(q): Query<Size>,
    headers: HeaderMap,
) -> ApiResult {
    ctx.app.store.image_path(&name).map_err(|_| gone())?;
    let display = ctx.app.store.settings().display();
    let (w, h) = (q.w.unwrap_or(display.width), q.h.unwrap_or(display.height));
    if !(1..=display.width).contains(&w) || !(1..=display.height).contains(&h) {
        return Err(ApiError::invalid(say!(de: "Diese Größe passt nicht auf das Display.", en: "This size doesn’t fit on the display.")));
    }
    let boxed = (w, h) != (display.width, display.height);
    let page = if boxed {
        PageRef::Inline(one_image(&ctx.app.store, &name, w, h, display))
    } else {
        PageRef::Photo { name: name.clone(), extra: None }
    };
    let client = format!("panel:{name}:{w}x{h}");
    let reply = screen::ask(&ctx, page, None, None, client, true).await?;
    let frame = if boxed { crop(&reply.frame, w, h) } else { reply.frame };
    let etag = format!("\"{}\"", frame.hash());
    let bytes = png(&frame, Look::Panel)?;
    Ok(cached(&headers, &etag, || file("image/png", bytes)))
}

/// Ein Design, das nur das Foto in der Box links oben zeigt.
fn one_image(
    store: &Store,
    name: &str,
    w: u32,
    h: u32,
    display: &eink_core::DisplayProfile,
) -> Design {
    let extra = store.photos().photos.remove(name).unwrap_or_default();
    let resize = if extra.fit == PhotoFit::Contain { "contain" } else { "cover" };
    let mut design = Design::new("panel", "panel");
    design.canvas = Canvas { width: display.width, height: display.height, ..Canvas::default() };
    let element: Result<Element, _> = serde_json::from_value(json!({
        "id": "bild", "type": "image", "x": 0, "y": 0, "width": w, "height": h,
        "properties": { "image": name, "resizeMode": resize },
    }));
    design.elements.extend(element.ok());
    design
}

fn crop(frame: &Frame, w: u32, h: u32) -> Frame {
    let (w, h) = (w.min(frame.width), h.min(frame.height));
    let pixels = frame
        .pixels
        .chunks_exact(frame.width.max(1) as usize)
        .take(h as usize)
        .flat_map(|row| &row[..w as usize])
        .copied()
        .collect();
    Frame { width: w, height: h, mode: frame.mode, pixels }
}

/// Je Foto steht unter `uses`, wer es noch braucht.
pub async fn trash(State(ctx): State<Ctx>) -> ApiResult {
    let list = ctx
        .write(|s| {
            let trash = s.photos().trash;
            let names: Vec<String> = trash.iter().map(|t| t.name.clone()).collect();
            let mut uses = s.photo_uses(&names);
            Ok(trash
                .into_iter()
                .map(|t| {
                    let used = uses.remove(&t.name);
                    let size = s.trash_size(&t.name);
                    let mut item = json!(t);
                    item["uses"] = json!(used);
                    item["size"] = json!(size);
                    item
                })
                .collect::<Vec<Value>>())
        })
        .await?;
    ok(&list)
}

#[derive(Deserialize)]
pub struct Names {
    names: Vec<String>,
}

/// Löscht einzelne Fotos im Papierkorb endgültig.
pub async fn erase(State(ctx): State<Ctx>, Json(body): Json<Names>) -> ApiResult {
    if body.names.len() > 1000 {
        return Err(ApiError::invalid(say!(de: "Bitte höchstens 1.000 Fotos auf einmal.", en: "Please no more than 1,000 photos at once.")));
    }
    ctx.write(move |s| s.erase_photos(&body.names)).await?;
    ctx.changed(Change::Photos);
    message(say!(de: "Endgültig gelöscht.", en: "Deleted for good."))
}

/// Frühere Angaben eines Fotos (Ausschnitt, Drehung, Regler), neueste zuerst.
/// Zurückholen: `extra` mit `PATCH /api/photos/{name}` schicken.
pub async fn history(State(ctx): State<Ctx>, Path(name): Path<String>) -> ApiResult {
    let list = ctx
        .write(move |s| {
            Ok(s.photo_history(&name)
                .into_iter()
                .take(50)
                .filter_map(|t| {
                    let extra = s.photo_version(&name, &t).ok()?;
                    Some(json!({ "timestamp": t, "extra": extra }))
                })
                .collect::<Vec<Value>>())
        })
        .await?;
    ok(&list)
}

pub async fn restore(State(ctx): State<Ctx>, Path(name): Path<String>) -> ApiResult {
    let store = ctx.app.store.clone();
    let (book, meta) = blocking(move || {
        store.untrash(&name)?;
        Ok::<_, StoreError>((store.photos(), find(&store, &name).ok_or(StoreError::NotFound)?))
    })
    .await?
    .map_err(|e| match e {
        StoreError::NotFound | StoreError::BadName => gone(),
        other => other.into(),
    })?;
    ctx.changed(Change::Photos);
    ok(&photo(&book, meta))
}

pub async fn empty_trash(State(ctx): State<Ctx>) -> ApiResult {
    ctx.write(|s| s.empty_trash()).await?;
    message(say!(de: "Der Papierkorb ist leer.", en: "The trash is empty."))
}

pub async fn albums(State(ctx): State<Ctx>) -> ApiResult {
    ok(&ctx.app.store.photos().albums)
}

#[derive(Deserialize)]
pub struct AlbumBody {
    name: Option<String>,
    photos: Option<Vec<String>>,
}

fn album_name(name: &str) -> ApiResult<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(ApiError::invalid(say!(de: "Bitte gib dem Album einen Namen (höchstens 100 Zeichen).", en: "Please give the album a name (up to 100 characters).")));
    }
    Ok(name.to_string())
}

/// Nur Fotos, die es gibt.
fn existing(store: &Store, photos: &[String]) -> Vec<String> {
    let known: BTreeSet<String> = store.images().into_iter().map(|m| m.filename).collect();
    photos.iter().filter(|p| known.contains(*p)).cloned().collect()
}

pub async fn create_album(State(ctx): State<Ctx>, Json(body): Json<AlbumBody>) -> ApiResult {
    let name = album_name(body.name.as_deref().unwrap_or_default())?;
    let stamp = ctx.now().as_millisecond();
    let album = ctx
        .write(move |s| {
            let photos = existing(s, &body.photos.unwrap_or_default());
            let mut made = None;
            s.edit_photos(|b| {
                let id = (0..)
                    .map(|n| format!("a-{stamp:x}-{n}"))
                    .find(|id| b.albums.iter().all(|a| &a.id != id))
                    .unwrap_or_default();
                let album = Album { id, name, photos };
                made = Some(album.clone());
                b.albums.push(album);
            })?;
            made.ok_or(StoreError::Conflict)
        })
        .await?;
    ctx.changed(Change::Photos);
    ok(&album)
}

pub async fn change_album(
    State(ctx): State<Ctx>,
    Path(id): Path<String>,
    Json(body): Json<AlbumBody>,
) -> ApiResult {
    let name = body.name.as_deref().map(album_name).transpose()?;
    if !ctx.app.store.photos().albums.iter().any(|a| a.id == id) {
        return Err(no_album());
    }
    let album = ctx
        .write(move |s| {
            let photos = body.photos.map(|p| existing(s, &p));
            let book = s.edit_photos(|b| {
                if let Some(a) = b.albums.iter_mut().find(|a| a.id == id) {
                    if let Some(name) = name {
                        a.name = name;
                    }
                    if let Some(photos) = photos {
                        a.photos = photos;
                    }
                }
            })?;
            book.albums.into_iter().find(|a| a.id == id).ok_or(StoreError::NotFound)
        })
        .await?;
    ctx.changed(Change::Photos);
    ok(&album)
}

#[derive(Deserialize)]
pub struct Force {
    #[serde(default)]
    force: bool,
}

pub async fn delete_album(
    State(ctx): State<Ctx>,
    Path(id): Path<String>,
    Query(q): Query<Force>,
) -> ApiResult {
    if !ctx.app.store.photos().albums.iter().any(|a| a.id == id) {
        return Err(no_album());
    }
    if !q.force {
        let used = used_by(&ctx.app.store, &Show::Album { id: id.clone() });
        if let Some(name) = used.first().and_then(|u| u["name"].as_str()) {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "in_use",
                say!(de: "Dieses Album ist eingeplant: „{name}“.", en: "This album is in the schedule: “{name}”."),
            )
            .with("used_by", &used));
        }
    }
    ctx.write(move |s| s.edit_photos(|b| b.albums.retain(|a| a.id != id))).await?;
    ctx.changed(Change::Photos);
    message(say!(de: "Album gelöscht, die Fotos bleiben.", en: "Album deleted, the photos stay."))
}
