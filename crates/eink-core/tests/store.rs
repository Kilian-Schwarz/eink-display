use eink_core::*;
use serde_json::json;

mod common;
use common::{at, photo, png, TempDir};

fn open(tmp: &TempDir) -> Store {
    Store::open(tmp.path()).unwrap()
}

/// `<vorn><8 Hexzeichen><hinten>`
fn assert_hashed(name: &str, front: &str, back: &str) {
    let hash = name.strip_prefix(front).and_then(|n| n.strip_suffix(back));
    let ok = hash.is_some_and(|h| h.len() == 8 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(ok, "{name}");
}

fn text(id: &str) -> Element {
    serde_json::from_value(
        json!({"id": id, "type": "text", "x": 1, "y": 2, "width": 3, "height": 4}),
    )
    .unwrap()
}

#[test]
fn fresh_folder_has_one_empty_active_design() {
    let tmp = TempDir::new("neu");
    let store = open(&tmp);
    assert!(store.is_pristine());
    assert_eq!(store.active_id().as_deref(), Some("design_default"));
    assert_eq!(store.settings(), Settings::default());
    assert_eq!(store.raw_settings().display_type, "");
    assert_eq!(store.auth_hash(), None);
    assert_eq!(store.hass(), None);
    assert!(store.last_frame().is_none());

    store.delete_design("design_default").unwrap();
    assert_eq!(store.designs().len(), 1, "ohne Design geht es nicht");
}

#[test]
fn design_life_cycle() {
    let tmp = TempDir::new("design");
    let store = open(&tmp);
    let t = at("2027-03-01T10:00:00Z");
    let d = store
        .create_design("Küche", vec![text("a")], Canvas::default(), t)
        .unwrap();
    assert!(d.id.starts_with("design_2027-03-01_10-00-00_"), "{}", d.id);
    assert!(!d.active);
    assert!(!store.is_pristine());
    assert_eq!(
        store.create_design(" ", vec![], Canvas::default(), t),
        Err(StoreError::BadName)
    );

    // Gleicher Inhalt: kein Schreiben, kein Verlauf.
    let same = DesignPatch {
        elements: Some(vec![text("a")]),
        ..Default::default()
    };
    assert_eq!(
        store
            .update_design(&d.id, same, at("2027-03-02T00:00:00Z"))
            .unwrap(),
        d
    );
    assert!(store.history(&d.id).is_empty());

    let rename = DesignPatch {
        name: Some("Flur".into()),
        ..Default::default()
    };
    assert_eq!(store.update_design(&d.id, rename, t).unwrap().name, "Flur");
    assert!(store.history(&d.id).is_empty());

    // Zwei Änderungen in derselben Sekunde ergeben zwei Stände.
    for id in ["b", "c"] {
        let patch = DesignPatch {
            elements: Some(vec![text(id)]),
            ..Default::default()
        };
        store.update_design(&d.id, patch, t).unwrap();
    }
    let history = store.history(&d.id);
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].description, "Flur - 1 elements");
    let back = store.restore(&d.id, &history[1].timestamp, t).unwrap();
    assert_eq!(back.elements[0].id, "a");
    assert_eq!(store.history(&d.id).len(), 3);

    store.activate(&d.id).unwrap();
    assert_eq!(open(&tmp).active_id().as_ref(), Some(&d.id));
    store.delete_design(&d.id).unwrap();
    assert_eq!(store.active_id().as_deref(), Some("design_default"));
    assert_eq!(store.design(&d.id).unwrap_err(), StoreError::NotFound);
    assert_eq!(store.history(&d.id).len(), 4, "auch gelöscht bleibt der Verlauf");
    assert_eq!(store.activate("gibt/es/nicht"), Err(StoreError::NotFound));
}

#[test]
fn plan_needs_the_current_revision() {
    let tmp = TempDir::new("plan");
    let store = open(&tmp);
    let (mut plan, rev) = store.plan();
    plan.entries.push(
        serde_json::from_value(json!({
            "id": "e", "name": "Advent", "enabled": true,
            "show": {"type": "design", "id": "x"},
            "when": {"dates": {"from": "12-01", "to": "12-24", "yearly": true}, "weekdays": ["mo", "su"]}
        }))
        .unwrap(),
    );
    let new = store.set_plan(plan.clone(), &rev).unwrap();
    assert_ne!(new, rev);
    assert_eq!(
        store.set_plan(plan.clone(), &rev),
        Err(StoreError::Conflict)
    );
    assert_eq!(
        open(&tmp).plan(),
        (plan, new),
        "Kennung übersteht den Neustart"
    );
}

#[test]
fn photo_life_cycle() {
    let tmp = TempDir::new("fotos");
    let store = open(&tmp);
    let t = at("2027-03-01T10:00:00Z");
    let a = store
        .add_image("Grüße (1).JPG.png", &photo(640, 320), t)
        .unwrap();
    // Fotos werden JPEG und heißen auch so.
    assert_hashed(&a.filename, "Gruesse (1)_JPG-", ".jpg");
    assert_eq!(a.original_name, "Grüße (1).JPG.png");
    assert_eq!((a.width, a.height, a.has_thumb), (640, 320, true));
    let b = store
        .add_image("../x/Grüße (1).JPG.png", &photo(20, 10), t)
        .unwrap();
    assert_hashed(&b.filename, "Gruesse (1)_JPG-", ".png");
    assert_ne!(a.filename, b.filename);
    // Derselbe Inhalt unter demselben Namen: Zähler als Rückfall.
    let again = store
        .add_image("Grüße (1).JPG.png", &photo(640, 320), t)
        .unwrap();
    assert_eq!(again.filename, a.filename.replace(".jpg", "-2.jpg"));
    store.trash_image(&again.filename, t).unwrap();
    store.empty_trash().unwrap();
    let thumb = std::fs::read(store.thumb_path(&a.filename).unwrap()).unwrap();
    assert_eq!(image_size(&thumb).unwrap(), (300, 150, "image/png"));

    store
        .edit_photos(|p| {
            p.albums.push(Album {
                id: "urlaub".into(),
                name: "Urlaub".into(),
                photos: vec![b.filename.clone(), a.filename.clone(), a.filename.clone()],
            });
            p.photos.insert(
                b.filename.clone(),
                PhotoExtra {
                    hidden: true,
                    ..Default::default()
                },
            );
            p.photos.insert(
                a.filename.clone(),
                PhotoExtra {
                    caption: "See".into(),
                    ..Default::default()
                },
            );
        })
        .unwrap();
    let names = |id| {
        Catalog::album(&store, id)
            .into_iter()
            .map(|k| k.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(names("urlaub"), [a.filename.as_str()]);
    assert_eq!(names(ALBUM_ALL), [a.filename.as_str()]);
    assert!(names("fehlt").is_empty());

    // Erinnerungen: nur mit Aufnahmedatum, sichtbar und nicht abgewählt.
    let mark = |f: fn(&mut PhotoExtra)| {
        store.edit_photos(|p| f(p.photos.get_mut(&a.filename).unwrap())).unwrap();
        names("erinnerungen:urlaub").len()
    };
    assert_eq!(mark(|_| ()), 0);
    assert_eq!(mark(|e| e.taken_at = Some("2024-06-10T12:00:00Z".parse().unwrap())), 1);
    assert_eq!(mark(|e| e.no_memory = true), 0);
    assert_eq!(names(ALBUM_ALL).len(), 1);
    assert_eq!(mark(|e| (e.no_memory, e.hidden) = (false, true)), 0);
    assert_eq!(mark(|e| (e.hidden, e.taken_at) = (false, None)), 0);

    store.trash_image(&a.filename, t).unwrap();
    assert!(names("urlaub").is_empty());
    assert_eq!(store.images().len(), 1);
    assert_eq!(store.image_path(&a.filename), Err(StoreError::NotFound));
    assert!(
        store.thumb_path(&a.filename).is_ok(),
        "Papierkorb zeigt Vorschaubilder"
    );
    assert_eq!(store.photos().trash[0].albums, ["urlaub"]);

    store.untrash(&a.filename).unwrap();
    assert_eq!(names("urlaub"), [a.filename.as_str()]);
    assert_eq!(
        store
            .images()
            .into_iter()
            .find(|m| m.filename == a.filename),
        Some(a.clone())
    );
    assert_eq!(MediaView::photo(&store, &a.filename).caption, "See");
    assert!(store.photos().trash.is_empty());

    // Auch nach Jahren verschwindet nichts von selbst.
    store.trash_image(&a.filename, t).unwrap();
    store
        .add_image("neu.png", &photo(9, 9), t + jiff::SignedDuration::from_hours(9000 * 24))
        .unwrap();
    assert_eq!(store.photos().trash.len(), 1);
    store.erase_photos(std::slice::from_ref(&b.filename)).unwrap();
    assert!(store.image_path(&b.filename).is_ok(), "nur aus dem Papierkorb");
    store.erase_photos(std::slice::from_ref(&a.filename)).unwrap();
    assert!(store.photos().trash.is_empty());
    assert!(!tmp.path().join("trash").join(&a.filename).exists());

    store.trash_image(&b.filename, t).unwrap();
    store.empty_trash().unwrap();
    assert_eq!(store.untrash(&b.filename), Err(StoreError::NotFound));
}

#[test]
fn bad_uploads_are_refused() {
    let tmp = TempDir::new("kaputt");
    let store = open(&tmp);
    let t = at("2027-03-01T10:00:00Z");
    assert_eq!(
        store.add_image("a.png", b"kein Bild", t),
        Err(StoreError::BadImage)
    );
    let whole = photo(100, 100);
    assert_eq!(
        store.add_image("a.png", &whole[..whole.len() / 2], t),
        Err(StoreError::BadImage)
    );
    assert_eq!(
        store.add_image("a.png", &vec![0; 11 << 20], t),
        Err(StoreError::TooLarge)
    );
    assert_eq!(
        store.add_font("a.exe", b"OTTO", t),
        Err(StoreError::BadImage)
    );
    assert!(store.images().is_empty());
    for name in ["../settings.json", ".x", "a/b.png", "", "a..b"] {
        assert_eq!(store.image_path(name), Err(StoreError::BadName), "{name}");
    }

    let font = store.add_font("Schön.ttf", b"\0\x01\0\0rest", t).unwrap();
    assert_eq!(font.filename, "Schoen.ttf");
    assert_eq!(store.fonts(), [font]);
    store.delete_font("Schoen.ttf").unwrap();
    assert!(store.fonts().is_empty());
}

/// Nobody knows what a damaged file said about reports, so they stay off.
#[test]
fn reports_are_off_while_the_settings_cannot_be_read() {
    let tmp = TempDir::new("melden");
    let file = tmp.path().join("eink.json");
    assert_eq!(open(&tmp).prefs().usage_reports, None);
    for text in ["{kaputt", r#"{"version": 1, "usage_reports": "nein"}"#] {
        std::fs::write(&file, text).unwrap();
        for _ in 0..2 {
            let store = open(&tmp);
            assert_eq!(store.prefs().usage_reports, Some(false), "{text}");
            assert!(!file.exists(), "a missing file still tells the pairing to doubt");
        }
    }
    open(&tmp).edit_prefs(|p| p.device_name = "flur".into()).unwrap();
    assert_eq!(open(&tmp).prefs().usage_reports, Some(false));
    std::fs::write(&file, r#"{"version": 9, "usage_reports": "neu"}"#).unwrap();
    assert_eq!(open(&tmp).prefs().usage_reports, Some(false));
    std::fs::write(&file, r#"{"version": 1}"#).unwrap();
    assert_eq!(open(&tmp).prefs().usage_reports, None);
}

#[test]
fn broken_files_are_set_aside_but_a_broken_password_locks() {
    let tmp = TempDir::new("defekt");
    std::fs::create_dir_all(tmp.path().join("designs")).unwrap();
    for f in [
        "settings.json",
        "photos.json",
        "auth.json",
        "designs/a.json",
    ] {
        std::fs::write(tmp.path().join(f), "{kaputt").unwrap();
    }
    std::fs::write(
        tmp.path().join("schedule.json"),
        r#"{"version": 7, "neu": 1}"#,
    )
    .unwrap();
    let store = open(&tmp);
    assert_eq!(store.problems().len(), 5, "{:?}", store.problems());
    assert_eq!(store.settings(), Settings::default());
    let hash = store
        .auth_hash()
        .expect("beschädigt heißt nicht: kein Passwort");
    assert!(!hash.starts_with('$'));
    assert!(store.set_auth_hash("$2b$x", true).is_err());
    assert!(tmp.path().join("auth.json").exists());
    let aside = std::fs::read_dir(tmp.path())
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".kaputt-")
        })
        .count();
    assert_eq!(aside, 2);

    // Dateien einer neueren Version nie überschreiben.
    let (mut plan, rev) = store.plan();
    plan.default = Some(Show::Album { id: "x".into() });
    assert!(matches!(store.set_plan(plan, &rev), Err(StoreError::Io(_))));
    let text = std::fs::read_to_string(tmp.path().join("schedule.json")).unwrap();
    assert!(text.contains("\"neu\": 1"));
}

#[test]
fn secrets_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new("geheim");
    let store = open(&tmp);
    store.set_auth_hash("$2b$10$abc", true).unwrap();
    assert_eq!(
        store.set_auth_hash("$2b$10$def", true),
        Err(StoreError::Conflict)
    );
    store.set_auth_hash("$2b$10$def", false).unwrap();
    assert_eq!(open(&tmp).auth_hash().as_deref(), Some("$2b$10$def"));

    let hass = HassConfig {
        base_url: "http://ha.local:8123".into(),
        token: "streng-geheim".into(),
    };
    store.set_hass(&hass).unwrap();
    assert!(!format!("{:?}", store.hass()).contains("streng"));

    let key = SourceKey::Calendar {
        url: "https://example.org/geheim.ics".into(),
    };
    let fetched = Fetched {
        data: SourceData::Calendar(vec![]),
        fetched_at: at("2027-01-01T00:00:00Z"),
        failing_since: None,
        error: Some(FetchError::Http(404)),
    };
    store.cache_put(&key, &fetched).unwrap();
    assert_eq!(store.cache_get(&key), Some(fetched));
    assert_eq!(store.cache_get(&SourceKey::System), None);
    let cached = std::fs::read_dir(tmp.path().join("cache"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert!(!cached.file_name().to_string_lossy().contains("geheim"));

    for path in [
        tmp.path().join("auth.json"),
        tmp.path().join("hass.json"),
        cached.path(),
    ] {
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{}", path.display());
    }
}

#[test]
fn settings_repair_themselves() {
    let tmp = TempDir::new("einstellungen");
    let raw = json!({
        "display_type": "", "refresh_interval": -5, "panel_image_mode": "quatsch",
        "sleep_start": "25:00", "sleep_end": "06:00"
    });
    std::fs::write(tmp.path().join("settings.json"), raw.to_string()).unwrap();
    let s = open(&tmp).settings();
    assert_eq!(s, Settings::default());
    assert!(settings::valid_quiet("23:00", "06:00"));
    assert!(!settings::valid_quiet("23:00", "23:00"));
    assert!(!settings::valid_quiet("2ä:00", "06:00"));
}

#[test]
fn state_and_frame_survive_a_restart() {
    let tmp = TempDir::new("zustand");
    let store = open(&tmp);
    let mut frame = Frame::filled(800, 480, PanelMode::Gray4, 3);
    frame.pixels[5] = 1;
    let state = State {
        frame: Some(frame.hash().to_string()),
        mode: Some(frame.mode),
        last_full: Some(at("2027-01-01T00:00:00Z")),
        over: Some(Override {
            show: OverrideShow::Hold { hold: true },
            until: None,
        }),
        ..State::default()
    };
    store.set_state(&state, Some(&frame)).unwrap();
    let store = open(&tmp);
    assert_eq!(store.state(), state);
    assert_eq!(store.last_frame(), Some(frame));
    store
        .set_state(
            &State {
                frame: Some("0".repeat(32)),
                ..state
            },
            None,
        )
        .unwrap();
    assert_eq!(store.last_frame(), None, "Bild passt nicht zum Zustand");
}

#[test]
fn decoding_covers_the_usual_formats() {
    let clear = png(2, 1, png::ColorType::Rgba, &[0, 0, 0, 0, 255, 0, 0, 255]);
    let d = decode_image(&clear).unwrap();
    assert_eq!(d.rgb, [255, 255, 255, 255, 0, 0]);
    assert!(d.graphic);
    let gray = png(2, 1, png::ColorType::Grayscale, &[7, 9]);
    assert_eq!(decode_image(&gray).unwrap().rgb, [7, 7, 7, 9, 9, 9]);
    assert!(!decode_image(&photo(64, 64)).unwrap().graphic);

    // Links blau, rechts rot.
    let jpeg = include_bytes!("data/zweifarbig.jpg");
    assert_eq!(image_size(jpeg).unwrap(), (24, 16, "image/jpeg"));
    let d = decode_image(jpeg).unwrap();
    assert!(d.rgb[0] < 80 && d.rgb[2] > 150, "{:?}", &d.rgb[..3]);
    assert!(
        d.rgb[23 * 3] > 150 && d.rgb[23 * 3 + 2] < 80,
        "{:?}",
        &d.rgb[69..72]
    );
    let tmp = TempDir::new("jpeg");
    let meta = open(&tmp)
        .add_image("IMG.JPEG", jpeg, at("2027-01-01T00:00:00Z"))
        .unwrap();
    assert_hashed(&meta.filename, "IMG-", ".jpg");
    assert_eq!(meta.mime_type, "image/jpeg");
}

#[test]
fn upload_from_a_file_equals_upload_from_memory_and_thumbnails_turn() {
    use std::io::Write;
    let tmp = TempDir::new("upload-file");
    let store = open(&tmp);
    let now = at("2027-03-01T10:00:00Z");
    let bytes = photo(60, 40);
    let mut upload = store.temp_upload().unwrap();
    upload.file.write_all(&bytes).unwrap();
    let added = store.add_image_file("Berg.png", &upload.path, now).unwrap();
    let meta = added.meta;
    assert_eq!(added.duplicate_of, None);
    let stored = std::fs::read(store.image_path(&meta.filename).unwrap()).unwrap();
    assert_eq!((meta.width, meta.height, meta.size), (60, 40, stored.len() as u64));
    drop(upload);
    let mut broken = store.temp_upload().unwrap();
    broken.file.write_all(b"kein Bild").unwrap();
    assert!(store.add_image_file("x.png", &broken.path, now).is_err());
    let path = broken.path.clone();
    drop(broken);
    assert!(!path.exists());
    assert_eq!(store.images().len(), 1);

    let thumb = std::fs::read(store.thumb_path(&meta.filename).unwrap()).unwrap();
    let upright = decode_image(&thumb).unwrap();
    for (degrees, size) in [(90, (40, 60)), (180, (60, 40)), (270, (40, 60))] {
        let turned = decode_image(&rotated_png(&thumb, degrees).unwrap()).unwrap();
        assert_eq!((turned.width, turned.height), size);
    }
    let quarter = rotated_png(&rotated_png(&thumb, 90).unwrap(), 270).unwrap();
    assert_eq!(decode_image(&quarter).unwrap().rgb, upright.rgb);
    // Eine Vierteldrehung: links unten wandert nach links oben.
    let turned = decode_image(&rotated_png(&thumb, 90).unwrap()).unwrap();
    assert_eq!(turned.rgb[..3], upright.rgb[(39 * 60) * 3..][..3]);
}
