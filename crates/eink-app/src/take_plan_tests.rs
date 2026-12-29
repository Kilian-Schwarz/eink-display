//! Alben und Einträge zwischen zwei echten Rahmen, samt Angriffen und Abriss.

use std::sync::atomic::Ordering;

use eink_core::*;
use serde_json::{json, Value};

use super::*;
use crate::take::tests::{el, flat, is, noise, pair, set_page, Pair, IDS, SAID};

fn set(p: &Pair, i: usize, plan: Value) {
    let store = p.f[i].store();
    let mut full = json!({ "version": 1 });
    full.as_object_mut().unwrap().extend(plan.as_object().unwrap().clone());
    let plan: Plan = serde_json::from_value(full).unwrap();
    eink_schedule::validate(&plan).unwrap();
    store.set_plan(plan, &store.plan().1).unwrap();
}

fn album(p: &Pair, i: usize, id: &str, name: &str, photos: &[&String]) {
    let photos = photos.iter().map(|s| s.to_string()).collect();
    p.f[i].store().edit_photos(|b| b.albums.push(Album { id: id.into(), name: name.into(), photos })).unwrap();
}

fn entry(id: &str, name: &str, show: Value, when: Value) -> Value {
    json!({ "id": id, "name": name, "enabled": true, "show": show, "when": when })
}

fn morning() -> Value {
    json!({ "weekdays": ["mo", "we"], "time": { "from": "06:30", "to": "09:00" } })
}

impl Pair {
    fn plan(&self) -> Plan {
        self.f[1].store().plan().0
    }
    fn theirs(&self) -> Vec<ShelfEntry> {
        self.f[1].look(IDS[0], PLAN, 0).unwrap().entries
    }
    fn whole(&self, what: &str, id: &str) -> Take {
        self.f[1].take_start(IDS[0], what, &[id.to_string()], false).unwrap();
        self.end()
    }
    fn copy_entry(&self, name: &str) -> Take {
        let e = self.theirs().into_iter().find(|e| e.name == name).unwrap_or_else(|| panic!("{name}"));
        self.whole(PLAN, &e.id)
    }
    fn albums(&self) -> Vec<Album> {
        self.f[1].store().photos().albums
    }
}

#[test]
fn an_album_comes_once_without_hidden_photos_and_goes_again() {
    let p = pair(true);
    let (a, b, hidden) = (p.photo(0, 1, false), p.photo(0, 2, false), p.photo(0, 3, false));
    p.f[0].store().edit_photos(|k| k.photos.entry(hidden.clone()).or_default().hidden = true).unwrap();
    album(&p, 0, "a-1", "Urlaub", &[&a, &hidden, &b]);
    album(&p, 0, "a-2", "Geheim", &[&hidden]);
    let list = p.f[1].look(IDS[0], ALBUMS, 0).unwrap().list;
    assert_eq!(list.iter().map(|x| (x.id.as_str(), x.title.as_str(), x.count)).collect::<Vec<_>>(), [("a-1", "Urlaub", 2)]);
    let inside = p.f[1].look(IDS[0], "album:a-1", 0).unwrap();
    assert_eq!((inside.total, inside.list.iter().any(|x| x.id == hidden)), (2, false));
    // Ein eigenes Album gleichen Namens, und a liegt hier schon.
    let own = p.photo(1, 9, false);
    album(&p, 1, "a-mein", "Urlaub", &[&own]);
    let same = p.f[1].store().add_image("anders.png", &noise(1, 60, 40), p.f[1].now()).unwrap().filename;

    let t = p.whole(ALBUMS, "a-1");
    assert_eq!((t.state, t.total, t.done, t.here, t.failed, t.fresh, t.added.len()), (TakeState::Done, 2, 2, 1, 0, 1, 1), "{t:?}");
    let made = p.albums().into_iter().find(|x| x.id == t.added[0]).unwrap();
    assert_eq!(made.name, "Urlaub (2)");
    assert!(made.photos.contains(&same) && made.photos.contains(&b) && made.photos.len() == 2);
    // Noch einmal: schon da.
    let again = p.whole(ALBUMS, "a-1");
    assert_eq!((again.added.len(), again.here, p.albums().len()), (0, 2, 2));
    p.f[1].store().edit_photos(|k| k.albums.retain(|x| x.id != t.added[0])).unwrap();
    let t = p.whole(ALBUMS, "a-1");
    assert_eq!((t.fresh, t.added.len()), (0, 1));
    assert_eq!(p.f[1].take_back().unwrap().state, TakeState::Undone);
    assert_eq!(p.albums().len(), 1);
    assert!(p.mine().contains(&b), "b war vor diesem Auftrag schon hier");
    // Ausgeblendetes oder Unbekanntes gibt es nicht.
    for id in ["a-2", "a-9"] {
        let t = p.whole(ALBUMS, id);
        assert_eq!((t.state, t.failed, t.added.len()), (TakeState::Done, 1, 0));
    }
    assert!(p.f[1].look(IDS[0], "album:a-2", 0).unwrap().list.is_empty());
}

#[test]
fn an_album_of_more_than_two_hundred_photos_comes_whole() {
    let p = pair(true);
    let dir = p.f[0].store().dir().join("uploaded_images");
    let mut names = Vec::new();
    for i in 0..230u32 {
        let name = format!("viele-{i:08x}.png");
        std::fs::write(dir.join(&name), noise(1000 + i, 8, 8)).unwrap();
        names.push(name);
    }
    album(&p, 0, "a-1", "Viele", &names.iter().collect::<Vec<_>>());
    let t = p.whole(ALBUMS, "a-1");
    assert_eq!((t.state, t.total, t.failed), (TakeState::Done, 230, 0), "{t:?}");
    assert_eq!(p.albums()[0].photos.len(), 230);
    p.f[1].take_back().unwrap();
    assert!(p.albums().is_empty() && p.mine().is_empty());
}

#[test]
fn an_entry_brings_its_content_and_leaves_the_rest_of_the_plan() {
    let p = pair(true);
    let (a, b, hidden) = (p.photo(0, 1, false), p.photo(0, 2, false), p.photo(0, 3, false));
    p.f[0].store().edit_photos(|k| k.photos.entry(hidden.clone()).or_default().hidden = true).unwrap();
    album(&p, 0, "a-1", "Urlaub", &[&a]);
    let page = set_page(&p, 0, "Küche", json!([el(1, "image", json!({ "src": b })), el(2, "widget_calendar", json!({ "icalUrl": "https://k.example/geheim" }))]), flat());
    let when = json!({ "dates": { "from": "12-24", "to": "01-06", "yearly": true }, "weekdays": ["sa"], "time": { "from": "22:00", "to": "06:00" } });
    set(&p, 0, json!({
        "playlists": [{ "id": "p-1", "name": "Mix", "every_minutes": 60, "order": "shuffle", "items": [
            { "type": "design", "id": page }, { "type": "album", "id": "a-1" }, { "type": "photo", "name": hidden }, { "type": "album", "id": "erinnerungen:a-1" }, { "type": "album", "id": "alle" }] }],
        "entries": [entry("e-1", "Feiertage", json!({ "type": "playlist", "id": "p-1" }), when.clone()), entry("e-2", "Nur versteckt", json!({ "type": "photo", "name": hidden }), morning())]
    }));
    let own = p.photo(1, 9, false);
    set(&p, 1, json!({ "default": { "type": "album", "id": "alle" }, "entries": [entry("m-1", "Meins", json!({ "type": "photo", "name": own }), morning())] }));
    // Andere Zeitzone, andere Ruhezeit: Die Uhrzeiten bleiben trotzdem gleich.
    p.f[1].store().edit_prefs(|k| k.timezone = "America/New_York".into()).unwrap();
    let before = (p.plan(), serde_json::to_string(&p.f[1].store().settings()).unwrap(), p.albums(), p.mine());

    let seen = p.theirs();
    let e = seen.iter().find(|e| e.name == "Feiertage").unwrap();
    assert_eq!(e.parts.iter().map(|x| (x.kind.as_str(), x.lacks.as_deref())).collect::<Vec<_>>(), [("page", None), ("album", None), ("photo", Some("hidden")), ("album", None), ("all", None)]);
    assert_eq!(e.parts[0].gaps, ["calendar"]);
    assert!(!serde_json::to_string(&seen).unwrap().contains(&hidden));

    let t = p.copy_entry("Feiertage");
    assert_eq!((t.state, t.failed, t.added.len(), t.gaps.clone()), (TakeState::Done, 1, 1, vec!["calendar".to_string()]), "{t:?}");
    let plan = p.plan();
    eink_schedule::validate(&plan).unwrap();
    assert_eq!((&plan.default, plan.entries.len(), plan.playlists.len()), (&before.0.default, 2, 1));
    assert!(plan.entries.contains(&before.0.entries[0]));
    let new = plan.entries.iter().find(|e| e.id == t.added[0]).unwrap();
    assert_eq!((new.name.as_str(), &new.when), ("Feiertage", &serde_json::from_value::<When>(when).unwrap()));
    let list = &plan.playlists[0];
    let album = &p.albums()[0].id;
    assert_eq!((list.every_minutes, list.order), (60, Order::Shuffle));
    assert_eq!(list.items, [Show::Design { id: t.open.clone() }, Show::Album { id: album.clone() }, Show::Album { id: format!("erinnerungen:{album}") }, Show::Album { id: "alle".into() }]);
    assert!(p.f[1].store().design(&t.open).is_ok());
    assert_eq!(serde_json::to_string(&p.f[1].store().settings()).unwrap(), before.1);
    // Noch einmal ändert nichts.
    let again = p.copy_entry("Feiertage");
    assert_eq!((again.added.len(), again.failed), (0, 0), "{again:?}");
    assert_eq!(p.plan(), plan);

    // Nichts zu zeigen: kein Eintrag.
    let t = p.copy_entry("Nur versteckt");
    assert_eq!((t.state, t.failed, t.added.len()), (TakeState::Done, 1, 0));
    assert_eq!(p.plan(), plan);
}

#[test]
fn undo_takes_out_the_entry_and_only_what_came_with_it() {
    let p = pair(true);
    let (a, b) = (p.photo(0, 1, false), p.photo(0, 2, false));
    album(&p, 0, "a-1", "Urlaub", &[&a, &b]);
    let page = set_page(&p, 0, "Küche", json!([el(1, "image", json!({ "src": b }))]), flat());
    set(&p, 0, json!({
        "playlists": [{ "id": "p-1", "name": "Mix", "every_minutes": 60, "order": "listed", "items": [{ "type": "design", "id": page }, { "type": "album", "id": "a-1" }] }],
        "entries": [entry("e-1", "Mix", json!({ "type": "playlist", "id": "p-1" }), morning())]
    }));
    set(&p, 1, json!({ "entries": [entry("m-1", "Meins", json!({ "type": "album", "id": "alle" }), json!({}))] }));
    let designs = |p: &Pair| p.f[1].store().designs().len();
    let before = (p.plan(), p.albums(), p.mine(), designs(&p));
    let t = p.copy_entry("Mix");
    assert_eq!((t.state, t.fresh), (TakeState::Done, 4), "{t:?}");
    // Der engere Eintrag steht vor dem ganztägigen, sonst käme er nie dran.
    assert_eq!(p.plan().entries[0].id, t.added[0]);
    // Inzwischen kommt ein eigener Eintrag dazu: Er bleibt.
    let (mut plan, rev) = p.f[1].store().plan();
    plan.entries.push(serde_json::from_value(entry("m-2", "Neu", json!({ "type": "album", "id": "alle" }), morning())).unwrap());
    p.f[1].store().set_plan(plan, &rev).unwrap();
    let t = p.f[1].take_back().unwrap();
    assert_eq!((t.state, t.added.len(), t.fresh), (TakeState::Undone, 0, 0));
    let now = p.plan();
    assert_eq!(now.entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["m-1", "m-2"]);
    assert!(now.playlists.is_empty() && now.entries[0] == before.0.entries[0]);
    assert_eq!((p.albums(), p.mine(), designs(&p)), (before.1, before.2, before.3));
    assert_eq!(p.f[1].take_back(), Err(PeerError::NotFound));
}

#[test]
fn the_plan_waits_until_everything_is_here() {
    let p = pair(true);
    let (a, b) = (p.photo(0, 1, true), p.photo(0, 2, true));
    album(&p, 0, "a-1", "Urlaub", &[&a, &b]);
    set(&p, 0, json!({ "entries": [entry("e-1", "Bilder", json!({ "type": "album", "id": "a-1" }), morning())] }));
    let before = p.plan();
    // Abriss im zweiten Foto.
    let mut photos = std::collections::HashSet::new();
    p.hook(move |m| !(is(m, "piece") && photos.insert(m["id"].to_string()) && photos.len() > 1 || is(m, "piece") && photos.len() > 1));
    let t = p.copy_entry("Bilder");
    assert_eq!((t.state, t.error, t.fresh, t.added.len()), (TakeState::Broken, Some(PeerError::Unreachable), 1, 0), "{t:?}");
    assert_eq!((p.plan(), p.albums().len()), (before.clone(), 0));
    // Weiter, dabei bricht jemand ab.
    let me = p.f[1].clone();
    p.hook(move |m| {
        if is(m, "piece") {
            me.takes.job.lock().unwrap().take.shown = false;
            me.takes.stop.store(true, Ordering::SeqCst);
        }
        true
    });
    p.f[1].take_again().unwrap();
    assert_eq!(p.end().state, TakeState::Stopped);
    assert_eq!((p.plan(), p.albums().len()), (before.clone(), 0));
    // Der Rahmen startet neu: Der Auftrag ist vergessen, das erste Foto nicht.
    *p.f[1].takes.job.lock().unwrap() = Job::default();
    p.hook(|_| true);
    let t = p.copy_entry("Bilder");
    assert_eq!((t.state, t.here, t.failed, t.added.len()), (TakeState::Done, 1, 0, 1), "{t:?}");
    assert_eq!((p.plan().entries.len(), p.albums()[0].photos.len()), (before.entries.len() + 1, 2));

    // Kein Platz: gar nicht erst anfangen.
    p.f[1].take_back().unwrap();
    p.f[1].store().trash_image(&a, p.f[1].now()).unwrap();
    p.space(Some((200 << 20) + 1000));
    let t = p.copy_entry("Bilder");
    assert_eq!((t.state, t.error, t.fresh), (TakeState::Broken, Some(PeerError::NoSpace), 0));
    assert_eq!(p.plan(), before);
    // Ein abgebrochener Auftrag lässt sich auch zurücknehmen.
    p.space(None);
    p.f[1].take_again().unwrap();
    assert_eq!(p.end().state, TakeState::Done);
}

#[test]
fn a_changed_entry_is_not_copied_unseen() {
    let p = pair(true);
    let a = p.photo(0, 1, false);
    let one = |to: &str| json!({ "entries": [entry("e-1", "Früh", json!({ "type": "photo", "name": a }), json!({ "time": { "from": "06:00", "to": to } }))] });
    set(&p, 0, one("08:00"));
    let id = p.theirs()[0].id.clone();
    set(&p, 0, one("12:00"));
    let t = p.whole(PLAN, &id);
    assert_eq!((t.state, t.failed, t.added.len(), p.plan().entries.len()), (TakeState::Done, 1, 0, 0));
    for bad in ["e-1", "../plan", "", "00000000000000EG"] {
        assert_eq!(p.f[1].take_start(IDS[0], PLAN, &[bad.into()], false), Err(PeerError::Invalid), "{bad}");
    }
    let two = [id.clone(), "0".repeat(16)];
    assert_eq!(p.f[1].take_start(IDS[0], PLAN, &two, false), Err(PeerError::Invalid));
    assert_eq!(p.f[1].take_start(IDS[0], ALBUMS, &["alle".into()], false), Err(PeerError::Invalid));
    assert_eq!(p.f[1].take_start(IDS[0], ALBUMS, &["a:b".into()], false), Err(PeerError::Invalid));
    assert_eq!(p.f[1].look(IDS[0], "album:../x", 0), Err(PeerError::Invalid));
    p.f[0].store().edit_prefs(|p| p.frames_may_look = Some(false)).unwrap();
    assert_eq!(p.f[1].look(IDS[0], PLAN, 0), Err(PeerError::Closed));
}

/// Jede Nachricht vor der Verschlüsselung, mit allem, was geheim ist, im Plan, in Alben und Seiten.
#[test]
fn no_secret_leaves_with_plan_or_albums_in_any_message() {
    let p = pair(true);
    let store = p.f[0].store();
    let (show, hide) = (p.photo(0, 7, false), p.photo(0, 8, false));
    store
        .edit_photos(|k| {
            k.photos.entry(hide.clone()).or_default().hidden = true;
            let e = k.photos.entry(show.clone()).or_default();
            (e.title, e.caption) = ("WIFI:S:geheim-13;P:geheim-14;;".into(), "https://geheim-15.example/login?key=geheim-16".into());
        })
        .unwrap();
    album(&p, 0, "a-1", "WIFI:T:WPA;S:geheim-1;P:geheim-2;;", &[&show, &hide]);
    album(&p, 0, "a-2", "geheim-3", &[&hide]);
    store.set_hass(&HassConfig { base_url: "http://geheim-haus.local:8123".into(), token: "geheim-token".into() }).unwrap();
    let page = set_page(&p, 0, "https://geheim-4.example/a.ics?key=geheim-5", json!([
        el(1, "widget_calendar", json!({ "icalUrl": "https://kalender.example/geheim-6" })),
        el(2, "widget_qr", json!({ "wifi": { "ssid": "geheim-7", "password": "geheim-8" } })),
        el(3, "text", json!({ "text": "Suppe" })),
    ]), flat());
    let item = json!([{ "type": "design", "id": page }, { "type": "album", "id": "a-1" }, { "type": "album", "id": "a-2" }, { "type": "photo", "name": hide }]);
    set(&p, 0, json!({
        "geheim-9": "geheim-10",
        "playlists": [{ "id": "p-1", "name": "geheim-11", "every_minutes": 60, "order": "listed", "items": item }],
        "entries": [entry("e-1", "webcal://geheim-12.example/x", json!({ "type": "playlist", "id": "p-1" }), morning()), entry("e-2", "Mittag", json!({ "type": "photo", "name": hide }), morning())]
    }));
    store.edit_prefs(|k| k.timezone = "Europe/Andorra".into()).unwrap();
    let list = p.theirs();
    p.f[1].look(IDS[0], ALBUMS, 0).unwrap();
    assert_eq!(p.whole(ALBUMS, "a-1").added.len(), 1);
    let t = p.whole(PLAN, &list[0].id);
    assert_eq!((t.state, t.added.len(), t.failed), (TakeState::Done, 1, 2), "{t:?}");
    let dir = store.dir().to_path_buf();
    let whole: Vec<u8> = SAID.lock().unwrap().iter().filter(|(d, _)| *d == dir).flat_map(|(_, b)| b.clone()).collect();
    let has = |n: &[u8]| whole.windows(n.len()).any(|w| w == n);
    assert!(has(b"Mittag") && has(b"Suppe") && has(b"06:30"), "die Prüfung sieht den Inhalt");
    let at = whole.windows(6).position(|w| w == b"geheim").map(|i| String::from_utf8_lossy(&whole[i.saturating_sub(150)..i + 20]).into_owned());
    assert_eq!(at, None);
    assert!(!has(hide.as_bytes()) && !has(b"Andorra"));
}
