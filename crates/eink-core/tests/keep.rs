//! Nichts geht verloren: Fassungen, Fotos, Stromausfall, volle Karte.

use eink_core::store::fault::{self, Fault};
use eink_core::*;

mod common;
use common::{at, png, TempDir};

const PAGE: &str = "design_default";

fn text(id: &str, content: &str) -> Element {
    serde_json::from_value(serde_json::json!({
        "id": id, "type": "text", "x": 1.5, "properties": { "content": content }
    }))
    .unwrap()
}

fn image(name: &str) -> Element {
    serde_json::from_value(serde_json::json!({
        "id": "b", "type": "image", "properties": { "image": name }
    }))
    .unwrap()
}

fn set(store: &Store, elements: Vec<Element>, t: jiff::Timestamp) -> Result<Design, StoreError> {
    store.update_design(PAGE, DesignPatch { elements: Some(elements), ..Default::default() }, t)
}

fn minute(i: usize) -> jiff::Timestamp {
    at("2027-01-01T00:00:00Z") + jiff::SignedDuration::from_mins(i as i64)
}

fn save(store: &Store, i: usize) {
    set(store, vec![text("a", &format!("Stand {i}")), text("b", "bleibt gleich")], minute(i)).unwrap();
}

/// Alle Stände, stückweise geholt.
fn walk(store: &Store, id: &str, limit: usize) -> Vec<String> {
    let (mut out, mut before) = (Vec::new(), None::<String>);
    loop {
        let page = store.history_page(id, before.as_deref(), limit);
        out.extend(page.items.into_iter().map(|e| e.timestamp));
        match page.next {
            Some(n) => before = Some(n),
            None => return out,
        }
    }
}

fn content(d: &Design) -> String {
    d.elements.first().map_or(String::new(), |e| {
        serde_json::to_value(e).unwrap()["properties"]["content"].as_str().unwrap().into()
    })
}

fn packs(tmp: &TempDir) -> Vec<std::path::PathBuf> {
    let mut p: Vec<_> = std::fs::read_dir(tmp.path().join("versions/design").join(PAGE))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    p.sort();
    p
}

#[test]
fn every_version_stays_and_go_still_sees_the_latest() {
    let tmp = TempDir::new("alle");
    let store = Store::open(tmp.path()).unwrap();
    for i in 0..200 {
        save(&store, i);
    }
    let all = walk(&store, PAGE, 7);
    assert_eq!(all.len(), 200);
    assert!(all.windows(2).all(|w| w[0] > w[1]), "neueste zuerst, nichts doppelt");
    assert_eq!(store.history_page(PAGE, None, 7).total, 200);
    let loose = std::fs::read_dir(tmp.path().join("designs/history").join(PAGE)).unwrap().count();
    assert!((9..=30).contains(&loose), "{loose}");
    // Stand 0 ist die leere Seite, danach je der vorige.
    for (i, t) in all.iter().rev().enumerate().skip(1).step_by(13) {
        assert_eq!(content(&store.snapshot(PAGE, t).unwrap().design), format!("Stand {}", i - 1));
    }
    let old = store.restore(PAGE, &all[195], minute(500)).unwrap();
    assert_eq!(content(&old), "Stand 3");
    // Ohne Änderung kein neuer Stand.
    let before = walk(&store, PAGE, 50).len();
    set(&store, old.elements.clone(), minute(501)).unwrap();
    assert_eq!(walk(&store, PAGE, 50).len(), before);
    drop(store);
    assert_eq!(walk(&Store::open(tmp.path()).unwrap(), PAGE, 50).len(), before);
}

#[test]
fn five_thousand_versions_stay_small_and_fast() {
    let tmp = TempDir::new("fuenftausend");
    let store = Store::open(tmp.path()).unwrap();
    // Lose Dateien wie von der alten Version, der nächste Stand zieht alle um.
    let dir = tmp.path().join("designs/history").join(PAGE);
    std::fs::create_dir_all(&dir).unwrap();
    let filler: Vec<Element> = (0..12).map(|i| text(&format!("e{i}"), "Etwas Text auf der Seite")).collect();
    let mut raw = 0;
    for i in 0..5000 {
        let mut d = Design::new(PAGE, "Küche");
        d.elements = filler.clone();
        d.elements.push(text("x", &format!("Stand {i}")));
        let t = minute(i).strftime("%Y-%m-%dT%H-%M-%S").to_string();
        let snap = HistorySnapshot { timestamp: t.clone(), description: "Küche - 13 elements".into(), saved_at: minute(i), design: d };
        let bytes = serde_json::to_vec_pretty(&snap).unwrap();
        raw += bytes.len() as u64;
        std::fs::write(dir.join(format!("{t}.json")), bytes).unwrap();
    }
    let begin = std::time::Instant::now();
    set(&store, vec![text("a", "neu")], minute(9000)).unwrap();
    let moved = begin.elapsed();
    let packed: u64 = packs(&tmp).iter().map(|p| std::fs::metadata(p).unwrap().len()).sum();
    println!("5000 Stände: {} KB lose, {} KB in {} Paketen, Umzug {moved:?}", raw >> 10, packed >> 10, packs(&tmp).len());
    assert!(packed * 10 < raw);
    assert!(std::fs::read_dir(&dir).unwrap().count() <= 30);

    let begin = std::time::Instant::now();
    let first = store.history_page(PAGE, None, 50);
    let one = begin.elapsed();
    assert_eq!((first.items.len(), first.total), (50, 5001));
    let begin = std::time::Instant::now();
    assert_eq!(walk(&store, PAGE, 50).len(), 5001);
    println!("erste Seite {one:?}, alle 101 Seiten {:?}", begin.elapsed());
    assert_eq!(store.snapshot(PAGE, "2027-01-01T00-07-00").unwrap().design.elements.len(), 13);
}

#[test]
fn a_damaged_pack_costs_only_itself() {
    let tmp = TempDir::new("paket");
    let store = Store::open(tmp.path()).unwrap();
    for i in 0..100 {
        save(&store, i);
    }
    let all = walk(&store, PAGE, 50);
    let files = packs(&tmp);
    assert!(files.len() >= 3);
    // Rumpf beschädigt: Liste vollständig, Öffnen meldet einen Fehler.
    let mut bytes = std::fs::read(&files[0]).unwrap();
    let last = bytes.len() - 3;
    bytes[last] ^= 0x55;
    std::fs::write(&files[0], &bytes).unwrap();
    assert_eq!(walk(&store, PAGE, 50), all);
    assert!(matches!(store.snapshot(PAGE, &all[99]), Err(StoreError::Io(_))));
    // Abgeschnitten: Der Rest bleibt, und es wird gesagt.
    let whole = std::fs::read(&files[1]).unwrap();
    for cut in [0, 10, 40] {
        std::fs::write(&files[1], &whole[..cut]).unwrap();
        let page = store.history_page(PAGE, None, 200);
        assert_eq!((page.items.len(), page.damaged), (all.len() - 21, 1));
    }
    save(&store, 101);
    assert!(files[1].exists(), "Beschädigtes löscht niemand");
}

#[test]
fn deleted_pages_keep_their_versions() {
    let tmp = TempDir::new("weg");
    let store = Store::open(tmp.path()).unwrap();
    let d = store.create_design("Küche", vec![text("a", "eins")], Canvas::default(), minute(0)).unwrap();
    let patch = DesignPatch { elements: Some(vec![text("a", "zwei")]), ..Default::default() };
    store.update_design(&d.id, patch, minute(1)).unwrap();
    store.delete_design(&d.id).unwrap();
    let gone = store.gone_designs();
    assert_eq!((gone.len(), gone[0].name.as_str(), gone[0].versions), (1, "Küche", 2));
    assert_eq!(content(&store.snapshot(&d.id, &gone[0].last).unwrap().design), "zwei");
    assert_eq!(store.forget_design(PAGE), Err(StoreError::Conflict));
    let back = store.revive_design(&d.id, minute(9)).unwrap();
    assert_eq!((content(&back).as_str(), back.active), ("zwei", false));
    assert!(store.gone_designs().is_empty());
    store.delete_design(&d.id).unwrap();
    store.forget_design(&d.id).unwrap();
    assert!(store.gone_designs().is_empty() && store.history(&d.id).is_empty());
}

#[test]
fn plan_and_photo_settings_have_versions() {
    let tmp = TempDir::new("plan");
    let store = Store::open(tmp.path()).unwrap();
    for i in 0..60 {
        let (mut plan, rev) = store.plan();
        plan.default = Some(Show::Design { id: format!("seite-{i}") });
        store.set_plan(plan, &rev).unwrap();
    }
    let page = store.plan_history(None, 100);
    assert_eq!(page.items.len(), 59, "der leere Anfang zählt nicht");
    let oldest = store.plan_version(&page.items[58].timestamp).unwrap();
    assert_eq!(oldest.default, Some(Show::Design { id: "seite-0".into() }));

    let a = store.add_image("a.png", &noisy(40, 30, 1), minute(0)).unwrap().filename;
    for rotate in [90, 180, 180, 270] {
        store.edit_photos(|b| b.photos.entry(a.clone()).or_default().rotate = rotate).unwrap();
    }
    let old = store.photo_history(&a);
    assert_eq!(old.len(), 2);
    assert_eq!(store.photo_version(&a, &old[1]).unwrap().rotate, 90);
    assert!(store.photo_history("anderes.png").is_empty());
}

/// Rauschen: viele Farben, kaum gleiche Nachbarn, also ein Foto.
fn noisy(w: u32, h: u32, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9) | 1;
    let pixels: Vec<u8> = (0..w * h * 3)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 24) as u8
        })
        .collect();
    png(w, h, png::ColorType::Rgb, &pixels)
}

#[test]
fn photos_know_who_needs_them() {
    let tmp = TempDir::new("braucht");
    let store = Store::open(tmp.path()).unwrap();
    let names: Vec<String> = (0..4)
        .map(|i| store.add_image("b.png", &noisy(20, 20, i + 5), minute(0)).unwrap().filename)
        .collect();
    // 0 nur in einer gepackten Fassung, 1 auf der Seite, 2 im Plan, 3 nirgends.
    set(&store, vec![image(&names[0])], minute(1)).unwrap();
    for i in 2..60 {
        save(&store, i);
    }
    set(&store, vec![image(&names[1])], minute(60)).unwrap();
    let (mut plan, rev) = store.plan();
    plan.default = Some(Show::Photo { name: names[2].clone() });
    store.set_plan(plan, &rev).unwrap();
    let uses = store.photo_uses(&names);
    assert!(uses[&names[0]].versions == 1 && uses[&names[0]].pages.is_empty());
    assert_eq!(uses[&names[1]].pages.len(), 1);
    assert!(uses[&names[2]].plan);
    assert!(!uses.contains_key(&names[3]));
}

/// Von Hand in den Ordner gelegt, aus einer Sicherung oder vom anderen Rahmen.
#[test]
fn missing_thumbnails_are_made_once() {
    let tmp = TempDir::new("miniatur");
    let store = Store::open(tmp.path()).unwrap();
    std::fs::write(tmp.path().join("uploaded_images/von-hand.png"), noisy(600, 300, 2)).unwrap();
    std::fs::write(tmp.path().join("trash/alt.png"), noisy(60, 30, 2)).unwrap();
    for (name, size) in [("von-hand.png", (300, 150)), ("alt.png", (60, 30))] {
        assert_eq!(store.thumb_path(name), Err(StoreError::NotFound));
        let path = store.make_thumb(name).unwrap();
        let (w, h, _) = image_size(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!((w, h), size);
        assert_eq!(store.thumb_path(name).unwrap(), path);
    }
    let bad = tmp.path().join("uploaded_images/kaputt.png");
    std::fs::write(&bad, b"\x89PNG\r\n\x1a\nnix").unwrap();
    for _ in 0..2 {
        assert_eq!(store.make_thumb("kaputt.png"), Err(StoreError::BadImage));
    }
    assert_eq!(store.make_thumb("fehlt.png"), Err(StoreError::NotFound));
}

/// Bricht an jeder einzelnen Stelle ab, an der auf die Karte geschrieben wird.
#[test]
fn power_cut_at_every_step_loses_nothing() {
    let mut steps = 0;
    for kind in ["seite", "loeschen", "foto", "papierkorb"] {
        for step in 0.. {
            let tmp = TempDir::new("strom");
            let store = Store::open(tmp.path()).unwrap();
            for i in 0..30 {
                save(&store, i);
            }
            let photo = store.add_image("f.png", &noisy(30, 20, 3), minute(0)).unwrap().filename;
            let before = walk(&store, PAGE, 50);
            let old: Vec<_> = before.iter().map(|t| store.snapshot(PAGE, t).unwrap()).collect();

            fault::arm(step, Fault::PowerCut);
            let result = match kind {
                // Der 31. Stand löst das Packen aus.
                "seite" => set(&store, vec![text("a", "neu")], minute(31)).map(drop),
                "loeschen" => store.delete_design(PAGE),
                "foto" => store.add_image("g.png", &noisy(30, 20, 4), minute(31)).map(drop),
                _ => store.trash_image(&photo, minute(31)),
            };
            let hit = fault::disarm();
            drop(store);

            let store = Store::open(tmp.path()).unwrap();
            assert!(store.problems().is_empty(), "{kind} {step}: {:?}", store.problems());
            let after = walk(&store, PAGE, 50);
            for (t, old) in before.iter().zip(&old) {
                assert!(after.contains(t), "{kind} {step}: Stand {t} fehlt");
                assert_eq!(&store.snapshot(PAGE, t).unwrap(), old, "{kind} {step}");
            }
            if result.is_err() && kind == "seite" {
                assert_eq!(content(&store.design(PAGE).unwrap()), "Stand 29");
            }
            let all: Vec<String> = store
                .images()
                .into_iter()
                .map(|m| m.filename)
                .chain(store.photos().trash.into_iter().map(|t| t.name))
                .collect();
            assert_eq!(all.iter().filter(|n| **n == photo).count(), 1, "{kind} {step}: {all:?}");
            // Danach geht alles normal weiter und die Reste verschwinden.
            if store.design(PAGE).is_ok() {
                for i in 40..75 {
                    save(&store, i);
                }
                let end = walk(&store, PAGE, 50);
                assert!(before.iter().all(|t| end.contains(t)));
                let total = store.history_page(PAGE, None, 1).total;
                assert_eq!(total, end.len(), "{kind} {step}");
            }
            if !hit {
                assert!(result.is_ok(), "{kind}: {result:?}");
                break;
            }
            steps += 1;
        }
    }
    println!("{steps} Abbruchstellen");
    assert!(steps > 60, "{steps}");
}

#[test]
fn a_full_card_refuses_but_never_destroys() {
    for step in 0..12 {
        let tmp = TempDir::new("voll");
        let store = Store::open(tmp.path()).unwrap();
        save(&store, 0);
        // Ohne Reserve: Fehler, alles bleibt beim Alten.
        fault::arm(step, Fault::Full);
        let r = set(&store, vec![text("a", "neu")], minute(5));
        let s = store.edit_prefs(|p| p.device_name = "neu".into());
        if fault::disarm() {
            assert!(r == Err(StoreError::Full) || s == Err(StoreError::Full), "{step}");
        }
        let again = Store::open(tmp.path()).unwrap();
        assert!(again.problems().is_empty());
        let now = content(&again.design(PAGE).unwrap());
        assert_eq!(now, if r.is_ok() { "neu" } else { "Stand 0" });
        assert_eq!(again.prefs(), store.prefs());

        // Mit Reserve gelingt dasselbe.
        store.tend_storage().unwrap();
        let reserve = tmp.path().join(".reserve");
        assert_eq!(std::fs::metadata(&reserve).unwrap().len(), 4 << 20);
        fault::arm(step, Fault::Full);
        set(&store, vec![text("a", "mit Reserve")], minute(6)).unwrap();
        store.edit_prefs(|p| p.device_name = "auch".into()).unwrap();
        fault::disarm();
        store.tend_storage().unwrap();
        assert!(reserve.exists(), "kommt wieder, sobald Platz ist");
    }
    // Ein Foto rührt die Reserve nicht an.
    let tmp = TempDir::new("voll-foto");
    let store = Store::open(tmp.path()).unwrap();
    store.tend_storage().unwrap();
    fault::arm(0, Fault::Full);
    assert_eq!(store.add_image("f.png", &noisy(9, 9, 1), minute(0)), Err(StoreError::Full));
    fault::disarm();
    assert!(tmp.path().join(".reserve").exists() && store.images().is_empty());
}

#[test]
fn storage_is_measured_and_the_cache_can_go() {
    let tmp = TempDir::new("platz");
    let store = Store::open(tmp.path()).unwrap();
    store.add_image("f.png", &noisy(50, 50, 1), minute(0)).unwrap();
    std::fs::create_dir_all(tmp.path().join("cache/photos/x")).unwrap();
    std::fs::write(tmp.path().join("cache/photos/x/1"), [0; 1000]).unwrap();
    std::fs::write(tmp.path().join("cache/kalender.json"), b"{}").unwrap();
    let s = store.storage().unwrap();
    assert!(s.free > 0 && s.total >= s.free);
    // Foto und Miniatur.
    assert_eq!((s.photos.files, s.cache.files, s.cache.bytes), (2, 2, 1002));
    store.clear_cache().unwrap();
    assert_eq!(store.storage().unwrap().cache.files, 1, "Abgerufenes bleibt");
    assert_eq!(StorageLevel::of(0), StorageLevel::Full);
    assert_eq!(StorageLevel::of(100 << 20), StorageLevel::Tight);
    assert_eq!(StorageLevel::of(1 << 40), StorageLevel::Ok);
}

#[test]
fn the_diary_stays_small_and_keeps_the_sums() {
    let tmp = TempDir::new("protokoll");
    let store = Store::open(tmp.path()).unwrap();
    let day = jiff::civil::date(2027, 1, 1);
    for i in 0..1500 {
        for kind in 0..40 {
            store.count_on(day + jiff::Span::new().days(i), &format!("art{kind}"), 2);
        }
        store.flush_diary();
    }
    let d = store.diary();
    let sum: u64 = d.periods.values().flat_map(|p| p.values()).map(|e| e.n).sum();
    assert_eq!(sum, 1500 * 40 * 2);
    let size = std::fs::metadata(tmp.path().join("diary.json")).unwrap().len();
    println!("4 Jahre mit 40 Arten am Tag: {} KB, {} Zeiträume", size >> 10, d.periods.len());
    assert!(size < 200 << 10, "{size}");
    store.note("start", &"v".repeat(500));
    let note = store.diary().periods.values().filter_map(|p| p.get("start")).map(|e| e.note.len()).max();
    assert_eq!(note, Some(60));
}

/// Die Uhr ging vor und ist wieder gestellt: Zurück kommt trotzdem der letzte
/// Stand, nicht der mit dem spätesten Datum.
#[test]
fn a_wrong_clock_does_not_bring_back_an_old_page() {
    let tmp = TempDir::new("uhr");
    let store = Store::open(tmp.path()).unwrap();
    let to = |t: &str| DesignPatch { elements: Some(vec![text("a", t)]), ..Default::default() };
    let d = store.create_design("Flur", vec![], Canvas::default(), at("2026-03-01T10:00:00Z")).unwrap();
    store.update_design(&d.id, to("eins"), at("2090-01-01T00:00:00Z")).unwrap();
    store.update_design(&d.id, to("zwei"), at("2090-01-01T00:01:00Z")).unwrap();
    store.update_design(&d.id, to("drei"), at("2026-03-01T10:05:00Z")).unwrap();
    store.delete_design(&d.id).unwrap();
    let back = store.revive_design(&d.id, at("2026-03-01T10:06:00Z")).unwrap();
    assert_eq!(content(&back), "drei");
}
