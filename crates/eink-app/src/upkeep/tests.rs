use super::*;

/// Landschaft mit Verlauf, Kanten und Struktur, `texture` in Stufen.
fn scene(w: u32, h: u32, texture: u32) -> Decoded {
    let mut seed = 7u32;
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let hill = 0.55 + 0.12 * (fx * 9.0).sin();
            let base = if fy < hill { [120.0 + 90.0 * fy, 160.0 + 60.0 * fy, 230.0] } else { [70.0 + 60.0 * fx, 120.0 - 50.0 * fy, 50.0] };
            let grain = (seed % (texture * 2 + 1)) as f32 - texture as f32;
            rgb.extend(base.map(|v| (v + grain).clamp(0.0, 255.0) as u8));
        }
    }
    Decoded { width: w, height: h, rgb, graphic: false }
}

fn png(d: &Decoded) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, d.width, d.height);
    e.set_color(png::ColorType::Rgb);
    e.write_header().unwrap().write_image_data(&d.rgb).unwrap();
    out
}

fn all(d: &Decoded) -> Shots {
    shots(d, &Adjust::default(), PhotoFit::Cover).unwrap()
}

fn store(name: &str) -> (PathBuf, Store) {
    let dir = std::env::temp_dir().join(format!("eink-upkeep-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir).unwrap();
    (dir, store)
}

#[test]
fn repacking_passes_and_visible_changes_do_not() {
    let old = scene(1500, 1000, 6);
    let a = all(&old);
    let new = intake(png(&old)).unwrap();
    assert_eq!(new.mime, "image/jpeg");
    assert!(same_on_panel(&a, &all(&decode_image(&new.bytes).unwrap())), "neu gepackt");
    // Kontrolle: Was man sähe, fällt durch.
    let mut patch = old.clone();
    for y in 400..480 {
        patch.rgb[(y * 1500 + 700) * 3..][..240].fill(20);
    }
    let mut flat = scene(1500, 1000, 0);
    flat.graphic = true;
    for (what, other) in [("Fleck", patch), ("Zeichnung", flat)] {
        assert!(!same_on_panel(&a, &all(&other)), "{what}");
    }
    // Gleichmäßig dunkler gleicht die Automatik aus, ohne sie fällt es auf.
    let mut darker = old.clone();
    darker.rgb.iter_mut().for_each(|v| *v = v.saturating_sub(4));
    assert!(same_on_panel(&a, &all(&darker)), "mit Automatik gleich");
    let plain = |d: &Decoded| shots(d, &Adjust { auto: false, ..Adjust::default() }, PhotoFit::Cover).unwrap();
    assert!(!same_on_panel(&plain(&old), &plain(&darker)), "vier Stufen dunkler");
}

#[test]
fn a_run_tries_first_then_replaces_and_resumes() {
    let (dir, s) = store("lauf");
    // Wie vom alten Programm abgelegt: große PNG, eins davon kaputt.
    let images = dir.join("uploaded_images");
    for (name, texture) in [("berg.png", 6), ("see.png", 8)] {
        std::fs::write(images.join(name), png(&scene(1200, 800, texture))).unwrap();
    }
    std::fs::write(images.join("kaputt.png"), b"\x89PNG\r\n\x1a\nnix").unwrap();
    let before = std::fs::read(images.join("berg.png")).unwrap();

    let trial = run(&s, OptimizeState::default(), |_| true);
    assert!(trial.done && !trial.running && trial.items.len() == 3);
    let result = |st: &OptimizeState, n: &str| st.items.iter().find(|i| i.name == n).unwrap().result;
    assert_eq!(result(&trial, "berg.png"), OptimizeResult::Smaller);
    assert_eq!(result(&trial, "kaputt.png"), OptimizeResult::Failed);
    assert_eq!(std::fs::read(images.join("berg.png")).unwrap(), before, "nur geprüft");

    // Nach dem ersten Foto anhalten, dann weiter: nichts doppelt.
    let apply = OptimizeState { apply: true, ..Default::default() };
    let half = run(&s, apply, |_| false);
    assert_eq!((half.items.len(), half.done), (1, false));
    let end = run(&s, half, |_| true);
    assert_eq!((end.items.len(), end.done), (3, true));
    let after = std::fs::read(images.join("berg.png")).unwrap();
    assert!(after.len() < before.len() && after.starts_with(&[0xff, 0xd8]), "gleicher Name, jetzt JPEG");
    let meta = s.images().into_iter().find(|m| m.filename == "berg.png").unwrap();
    assert_eq!((meta.mime_type.as_str(), meta.size, meta.width), ("image/jpeg", after.len() as u64, 1200));
    assert_eq!(std::fs::read(images.join("kaputt.png")).unwrap().len(), 11, "bleibt liegen");
    // Ein zweiter Lauf findet nichts mehr.
    let again = run(&s, OptimizeState { apply: true, ..Default::default() }, |_| true);
    assert!(again.items.iter().all(|i| i.result != OptimizeResult::Smaller));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Mit einer Kopie echter Daten: `EINK_ECHTE_DATEN=<ordner>`. Gibt nur Zahlen aus.
#[test]
fn a_copy_of_real_data() {
    let Some(from) = std::env::var_os("EINK_ECHTE_DATEN") else { return };
    let dir = std::env::temp_dir().join(format!("eink-echt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let ok = std::process::Command::new("cp").arg("-R").arg(&from).arg(&dir).status().unwrap();
    assert!(ok.success());
    let result = std::panic::catch_unwind(|| {
        let s = Store::open(&dir).unwrap();
        assert!(s.problems().is_empty());
        let versions = |s: &Store| {
            s.designs()
                .iter()
                .flat_map(|d| s.history(&d.id).into_iter().map(|h| s.snapshot(&d.id, &h.timestamp).unwrap()).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        let old = versions(&s);
        for d in s.designs() {
            for i in 0..40 {
                let mut elements = s.design(&d.id).unwrap().elements.clone();
                if let Some(e) = elements.first_mut() {
                    e.x += f64::from(i % 7) + 1.0;
                }
                let patch = eink_core::DesignPatch { elements: Some(elements), ..Default::default() };
                s.update_design(&d.id, patch, jiff::Timestamp::now()).unwrap();
            }
        }
        let new = versions(&s);
        assert!(old.iter().all(|o| new.contains(o)), "jeder alte Stand ist noch da und gleich");
        let size = s.storage().unwrap().versions;
        println!("{} alte Stände, {} jetzt, {} KB in {} Dateien", old.len(), new.len(), size.bytes >> 10, size.files);
        let end = run(&s, OptimizeState { apply: true, ..Default::default() }, |_| true);
        for (i, item) in end.items.iter().enumerate() {
            println!("Foto {i}: {} KB -> {} KB {:?}", item.before >> 10, item.after >> 10, item.result);
        }
        let names: Vec<String> = s.images().into_iter().map(|m| m.filename).collect();
        println!("{} von {} Fotos werden gebraucht", s.photo_uses(&names).len(), names.len());
    });
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(result.is_ok());
}
