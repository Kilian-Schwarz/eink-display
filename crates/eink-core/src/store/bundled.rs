//! The 16 pictures every frame ships with (`bundled/`, see CREDITS.md there).
//!
//! They live in the program and become ordinary photos only when needed: on a
//! new frame without own photos, or on request. From then on hiding and deleting
//! work as for any photo. They are never exchanged with a partner frame.

use jiff::Timestamp;

use super::photos::{put_image, IMAGES, THUMBS, TRASH};
use super::{fs, Store, StoreError};
use crate::design::Props;
use crate::media::ImageMeta;
use crate::photos::{Album, Focus, PhotoBook, PhotoExtra};

pub const BUNDLED_ALBUM: &str = "bundled";
/// Keys in `photos.json`: how far the pictures got, and whether this frame
/// started out empty.
const STATE: &str = "bundled";
const NEW_FRAME: &str = "new_frame";
/// Free space that must remain, as for uploads.
const KEEP_FREE: u64 = 50 << 20;

struct Picture {
    name: &'static str,
    title: &'static str,
    title_en: &'static str,
    focus: (f32, f32),
    bytes: &'static [u8],
}

macro_rules! picture {
    ($name:literal, $title:literal, $title_en:literal, $x:literal, $y:literal) => {
        Picture { name: $name, title: $title, title_en: $title_en, focus: ($x, $y), bytes: include_bytes!(concat!("../../bundled/", $name)) }
    };
}

const PICTURES: [Picture; 16] = [
    picture!("bundled-mountain-lake.jpg", "Berge mit Tannen am See", "Mountain lake with fir trees", 0.51, 0.35),
    picture!("bundled-misty-forest.jpg", "Nebelwald im Morgenlicht", "Misty forest at dawn", 0.52, 0.45),
    picture!("bundled-northern-lights.jpg", "Nordlicht über der Hütte", "Northern lights over a cabin", 0.51, 0.6),
    picture!("bundled-lighthouse.jpg", "Leuchtturm mit Brandung", "Lighthouse and surf", 0.54, 0.5),
    picture!("bundled-dunes.jpg", "Dünen mit Strandhafer", "Dunes with beach grass", 0.49, 0.55),
    picture!("bundled-sunset-cliffs.jpg", "Steilküste bei Sonnenuntergang", "Cliffs at sunset", 0.5, 0.55),
    picture!("bundled-birch-moon.jpg", "Birken im Wintermond", "Birches under a winter moon", 0.5, 0.45),
    picture!("bundled-alpine-meadow.jpg", "Almwiese mit Heuhütte", "Alpine meadow with hay hut", 0.51, 0.5),
    picture!("bundled-poppy-field.jpg", "Mohnfeld", "Poppy field", 0.55, 0.5),
    picture!("bundled-desert-mesas.jpg", "Tafelberge in der Wüste", "Desert mesas", 0.5, 0.5),
    picture!("bundled-bamboo.jpg", "Bambus im Dunst", "Bamboo in the mist", 0.5, 0.4),
    picture!("bundled-calm-sailboat.jpg", "Segelboot bei Windstille", "Sailboat on calm water", 0.53, 0.5),
    picture!("bundled-cherry-branch.jpg", "Kirschblüten mit Meise", "Cherry blossom with a tit", 0.5, 0.45),
    picture!("bundled-balloons.jpg", "Heißluftballons über Hügeln", "Hot-air balloons over hills", 0.5, 0.45),
    picture!("bundled-river-town.jpg", "Alte Stadt am Fluss bei Nacht", "Old river town at night", 0.5, 0.55),
    picture!("bundled-snow-fox.jpg", "Fuchs im Schnee", "Fox in the snow", 0.53, 0.65),
];

pub fn is_bundled(name: &str) -> bool {
    PICTURES.iter().any(|p| p.name == name)
}

/// Auch dann da, wenn das Bild hier gelöscht wurde.
pub fn bundled_bytes(name: &str) -> Option<&'static [u8]> {
    PICTURES.iter().find(|p| p.name == name).map(|p| p.bytes)
}

impl Store {
    fn bundled_state(&self) -> Option<String> {
        self.0.photos.get().extra.get(STATE).and_then(|v| v.as_str()).map(str::to_owned)
    }

    fn set_bundled_state(&self, state: &str) -> Result<(), StoreError> {
        self.edit_book(|b| drop(b.extra.insert(STATE.into(), state.into())))
    }

    fn has_own_photos(&self) -> bool {
        self.images().iter().any(|m| !is_bundled(&m.filename))
    }

    /// Call once at program start: a frame that was never used gets the
    /// pictures as soon as it has something to show. Existing frames never do.
    pub fn mark_new_frame(&self) -> Result<(), StoreError> {
        let unused = self.0.no_book
            && !self.0.dir.join("settings.json").exists()
            && self.auth_hash().is_none()
            && self.is_pristine()
            && self.plan().0 == Default::default()
            && self.images().is_empty()
            && self.photos().trash.is_empty();
        if !unused {
            return Ok(());
        }
        self.edit_book(|b| {
            b.extra.insert(STATE.into(), "waiting".into());
            b.extra.insert(NEW_FRAME.into(), true.into());
        })
    }

    /// Writes the pictures if a new frame is still waiting for them. Cheap
    /// otherwise, so the engine may ask before every picture change.
    pub fn place_bundled_if_waiting(&self, now: Timestamp) -> Result<(), StoreError> {
        if self.bundled_state().as_deref() != Some("waiting") {
            return Ok(());
        }
        // Own photos came first: nothing to fill in.
        if self.has_own_photos() {
            return self.set_bundled_state("auto");
        }
        self.place(now, false, &|_| true)?;
        self.set_bundled_state("auto")
    }

    /// On request: brings back every missing picture, also from the trash.
    /// Returns how many came back.
    pub fn add_bundled(&self, now: Timestamp) -> Result<usize, StoreError> {
        let added = self.place(now, true, &|_| true)?;
        self.set_bundled_state("added")?;
        Ok(added)
    }

    pub fn bundled_missing(&self) -> usize {
        PICTURES.iter().filter(|p| !self.path(IMAGES).join(p.name).is_file()).count()
    }

    /// A new frame on which nobody has chosen a page yet shows its photos in turn.
    pub(super) fn bundled_idle(&self) -> bool {
        self.0.photos.get().extra.get(NEW_FRAME).and_then(|v| v.as_bool()) == Some(true)
            && self.active_id().and_then(|id| self.design(&id).ok()).is_some_and(|d| {
                d.id == "design_default" && d.elements.is_empty() && d.timestamp == "initial"
            })
    }

    /// Pictures placed by the frame itself leave "all photos" once there are own ones.
    pub(super) fn bundled_step_aside(book: &PhotoBook, images: &[ImageMeta]) -> bool {
        book.extra.get(STATE).and_then(|v| v.as_str()) == Some("auto")
            && images.iter().any(|m| !is_bundled(&m.filename))
    }

    pub(super) fn place(&self, now: Timestamp, restore: bool, want: &dyn Fn(&str) -> bool) -> Result<usize, StoreError> {
        let mut added = 0;
        if restore {
            for p in PICTURES.iter().filter(|p| want(p.name)) {
                if self.path(TRASH).join(p.name).is_file() && !self.path(IMAGES).join(p.name).exists() {
                    self.untrash(p.name)?;
                    added += 1;
                }
            }
        }
        let missing: Vec<&Picture> = PICTURES
            .iter()
            .filter(|p| want(p.name))
            .filter(|p| !self.path(IMAGES).join(p.name).exists() && !self.path(TRASH).join(p.name).exists())
            .collect();
        let size: u64 = missing.iter().map(|p| p.bytes.len() as u64).sum();
        if !missing.is_empty() && fs::space(&self.0.dir)?.0 < KEEP_FREE + size {
            return Err(StoreError::Full);
        }
        // Titles and album name are written once, in the frame's language of now.
        let lang = self.raw_settings().lang();
        self.before_write()?;
        let _guard = self.lock_files();
        for p in &missing {
            // A leftover thumbnail would block the new one.
            let _ = std::fs::remove_file(self.path(THUMBS).join(p.name));
            fs::write_new(&self.path(IMAGES).join(p.name), p.bytes, fs::PUBLIC)?;
        }
        self.edit_media(|m| {
            for p in &missing {
                put_image(m, meta(p, lang.pick(p.title, p.title_en), now));
            }
        })?;
        self.edit_book(|b| {
            for p in &missing {
                b.photos.entry(p.name.into()).or_insert_with(|| PhotoExtra {
                    focus: Some(Focus { x: p.focus.0, y: p.focus.1 }),
                    title: lang.pick(p.title, p.title_en).into(),
                    ..PhotoExtra::default()
                });
            }
            let at = b.albums.iter().position(|a| a.id == BUNDLED_ALBUM).unwrap_or_else(|| {
                b.albums.push(Album { id: BUNDLED_ALBUM.into(), name: lang.pick("Mitgeliefert", "Included pictures").into(), photos: Vec::new() });
                b.albums.len() - 1
            });
            let there = PICTURES.iter().filter(|p| self.path(IMAGES).join(p.name).is_file());
            for p in there {
                if !b.albums[at].photos.iter().any(|n| n == p.name) {
                    b.albums[at].photos.push(p.name.to_owned());
                }
            }
        })?;
        Ok(added + missing.len())
    }
}

fn meta(p: &Picture, title: &str, now: Timestamp) -> ImageMeta {
    let (width, height, mime) = crate::decode::image_size(p.bytes).unwrap_or((0, 0, ""));
    ImageMeta {
        filename: p.name.into(),
        original_name: format!("{title}.jpg"),
        uploaded_at: now,
        size: p.bytes.len() as u64,
        width,
        height,
        mime_type: mime.into(),
        has_thumb: false,
        extra: Props::new(),
    }
}
