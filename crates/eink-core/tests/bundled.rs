//! The pictures that ship with the frame: when they appear and when they stay away.

use eink_core::store::fault::{self, Fault};
use eink_core::*;

mod common;
use common::{at, photo, TempDir};

fn open(tmp: &TempDir) -> Store {
    let store = Store::open(tmp.path()).unwrap();
    store.mark_new_frame().unwrap();
    store
}

fn now() -> jiff::Timestamp {
    at("2026-12-27T12:00:00Z")
}

fn all(store: &Store) -> Vec<String> {
    Catalog::album(store, ALBUM_ALL).into_iter().map(|k| k.name).collect()
}

#[test]
fn a_new_frame_gets_all_sixteen_when_first_needed() {
    let tmp = TempDir::new("b-new");
    let store = open(&tmp);
    assert!(store.images().is_empty(), "nothing is written before it is needed");
    assert!(store.idle_album());
    store.place_bundled_if_waiting(now()).unwrap();
    assert_eq!(store.images().len(), 16);
    assert_eq!(store.bundled_missing(), 0);
    assert_eq!(Catalog::album(&store, BUNDLED_ALBUM).len(), 16);
    assert_eq!(all(&store).len(), 16);
    let book = store.photos();
    assert_eq!(book.albums[0].name, "Mitgeliefert");
    for m in store.images() {
        assert!(is_bundled(&m.filename), "{}", m.filename);
        assert_eq!((m.width, m.height), (1600, 960));
        let extra = &book.photos[&m.filename];
        assert!(extra.focus.is_some() && !extra.title.is_empty());
    }
    // They stay local: nothing of them is offered to a partner frame.
    let offered = store.sync_items().unwrap();
    assert!(offered.keys().all(|k| !k.starts_with("photo/") && !k.starts_with("album/")), "{:?}", offered.keys());
}

#[test]
fn an_english_frame_gets_english_titles() {
    let tmp = TempDir::new("b-english");
    let store = open(&tmp);
    store.edit_settings(|s| s.language = "en".into()).unwrap();
    store.add_bundled(now()).unwrap();
    let book = store.photos();
    assert_eq!(book.albums[0].name, "Included pictures");
    assert_eq!(book.photos["bundled-poppy-field.jpg"].title, "Poppy field");
}

#[test]
fn own_photos_push_them_out_of_all_photos() {
    let tmp = TempDir::new("b-own");
    let store = open(&tmp);
    store.place_bundled_if_waiting(now()).unwrap();
    let own = store.add_image("eigen.png", &photo(64, 48), now()).unwrap().filename;
    assert_eq!(all(&store), [own]);
    assert_eq!(Catalog::album(&store, BUNDLED_ALBUM).len(), 16, "the album stays");
    assert_eq!(store.images().len(), 17);
}

#[test]
fn own_photos_before_the_first_need_mean_nothing_is_written() {
    let tmp = TempDir::new("b-first");
    let store = open(&tmp);
    store.add_image("eigen.png", &photo(64, 48), now()).unwrap();
    store.place_bundled_if_waiting(now()).unwrap();
    assert_eq!(store.images().len(), 1);
    assert!(store.idle_album(), "own photos are shown without further setup");
}

#[test]
fn an_existing_frame_is_left_alone_until_asked() {
    for with_photo in [true, false] {
        let tmp = TempDir::new("b-old");
        // A frame that was set up before: settings are on disk.
        let before = Store::open(tmp.path()).unwrap();
        before.edit_settings(|s| s.setup_completed = true).unwrap();
        if with_photo {
            before.add_image("eigen.png", &photo(64, 48), now()).unwrap();
        }
        let store = open(&tmp);
        store.place_bundled_if_waiting(now()).unwrap();
        assert_eq!(store.images().len(), usize::from(with_photo), "{with_photo}");
        assert!(!store.idle_album());
        assert_eq!(store.bundled_missing(), 16);
        assert_eq!(store.add_bundled(now()).unwrap(), 16);
        assert_eq!(all(&store).len(), 16 + usize::from(with_photo), "asked for, so they count");
        assert!(!store.idle_album());
    }
}

#[test]
fn hidden_and_deleted_stay_so_after_a_restart() {
    let tmp = TempDir::new("b-gone");
    let store = open(&tmp);
    store.place_bundled_if_waiting(now()).unwrap();
    let names = all(&store);
    store.edit_photos(|b| b.photos.get_mut(&names[0]).unwrap().hidden = true).unwrap();
    store.trash_image(&names[1], now()).unwrap();
    store.trash_image(&names[2], now()).unwrap();
    store.erase_photos(&names[2..3]).unwrap();
    let store = open(&tmp);
    store.place_bundled_if_waiting(now()).unwrap();
    assert_eq!(all(&store).len(), 13);
    assert_eq!(store.bundled_missing(), 2);

    // Deleting every single one does not bring them back either.
    for name in store.images().iter().map(|m| m.filename.clone()) {
        store.trash_image(&name, now()).unwrap();
    }
    store.empty_trash().unwrap();
    let store = open(&tmp);
    store.place_bundled_if_waiting(now()).unwrap();
    assert!(store.images().is_empty());

    // On request they all return; a hidden one that was only hidden stays hidden.
    assert_eq!(store.add_bundled(now()).unwrap(), 16);
    assert_eq!(store.add_bundled(now()).unwrap(), 0);
    assert_eq!(Catalog::album(&store, BUNDLED_ALBUM).len(), 16);
}

#[test]
fn the_button_also_brings_back_from_the_trash() {
    let tmp = TempDir::new("b-back");
    let store = open(&tmp);
    store.place_bundled_if_waiting(now()).unwrap();
    let name = all(&store)[0].clone();
    store.trash_image(&name, now()).unwrap();
    assert_eq!(store.add_bundled(now()).unwrap(), 1);
    assert!(store.photos().trash.is_empty());
    assert_eq!(all(&store).len(), 16);
}

#[test]
fn a_full_card_refuses_and_tries_again_later() {
    let tmp = TempDir::new("b-full");
    let store = open(&tmp);
    for after in [0, 3, 9] {
        fault::arm(after, Fault::Full);
        assert_eq!(store.place_bundled_if_waiting(now()), Err(StoreError::Full), "{after}");
        fault::disarm();
    }
    store.place_bundled_if_waiting(now()).unwrap();
    assert_eq!(all(&store).len(), 16);
    assert_eq!(Catalog::album(&store, BUNDLED_ALBUM).len(), 16);
    assert!(Store::open(tmp.path()).unwrap().problems().is_empty());
}

/// Eine Seite vom Partner zeigt ein mitgeliefertes Bild, das hier fehlt.
#[test]
fn a_page_from_a_partner_brings_its_shipped_picture() {
    let dir = std::env::temp_dir().join(format!("eink-p1-bild-{}", std::process::id()));
    let s = eink_core::Store::open(&dir).unwrap();
    s.add_bundled(jiff::Timestamp::now()).unwrap();
    let names: Vec<String> = s.images().into_iter().map(|m| m.filename).collect();
    for n in &names {
        s.trash_image(n, jiff::Timestamp::now()).unwrap();
    }
    assert!(s.images().is_empty());
    let put = |key: &str, doc| eink_core::Put { key: key.into(), doc: Some(doc), blob: None, was: None, keep: false };
    let page = |p: serde_json::Value| serde_json::json!({ "name": "x", "elements": [{ "id": "b", "type": "image",
        "x": 0, "y": 0, "width": 9, "height": 9, "zIndex": 1, "properties": p }] });
    let doc = page(serde_json::json!({ "src": format!("/uploaded_images/{}", names[0]) }));
    assert!(s.sync_apply(&[put("design/a", doc)])[0].is_ok());
    let now: Vec<String> = s.images().into_iter().map(|m| m.filename).collect();
    assert_eq!(now, [names[0].clone()], "genau dieses eine");
    assert!(s.sync_apply(&[put("design/b", page(serde_json::json!({ "album": "bundled" })))])[0].is_ok());
    assert_eq!(s.images().len(), names.len(), "das Album braucht alle");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn templates_travel_with_their_trash_and_a_broken_one_is_not_deleted() {
    let dir = std::env::temp_dir().join(format!("eink-p1-vorlage-{}", std::process::id()));
    let s = eink_core::Store::open(&dir).unwrap();
    let now = jiff::Timestamp::now();
    let t = s.create_template("Eins", "", Default::default(), Vec::new(), now).unwrap();
    let key = format!("template/{}", t.id);
    let live = s.sync_items().unwrap()[&key].doc.clone();
    s.delete_template(&t.id, now).unwrap();
    let gone = s.sync_items().unwrap()[&key].doc.clone();
    assert!(live["deleted_at"].is_null() && !gone["deleted_at"].is_null());
    let put = |doc| [eink_core::Put { key: key.clone(), doc, blob: None, was: None, keep: false }];
    assert_eq!(s.sync_apply(&put(Some(live.clone())))[0].as_ref().unwrap().as_ref(), Some(&live));
    assert_eq!((s.templates().unwrap().len(), s.gone_templates().unwrap().len()), (1, 0));
    std::fs::write(dir.join("templates").join(format!("{}.json", t.id)), "{kaputt").unwrap();
    assert!(s.sync_items().unwrap()[&key].doc.is_null(), "da, aber ohne Inhalt");
    assert!(s.sync_apply(&put(None))[0].is_ok());
    assert!(!s.sync_items().unwrap().contains_key(&key));
    let _ = std::fs::remove_dir_all(dir);
}
