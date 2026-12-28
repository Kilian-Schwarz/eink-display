//! Die Oberfläche lässt weg, was unterwegs nicht geht. Ihre Liste muss die der Leitung sein.
use eink_tunnel::routen::{ROUTEN, Recht};
use std::path::{Path, PathBuf};

fn js() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/js")
}

/// Alles in einfachen Anführungszeichen, das wie „METHODE /pfad“ aussieht.
fn wege(text: &str) -> Vec<&str> {
    text.split('\'').filter(|t| t.split_once(' ').is_some_and(|(m, p)| ["GET", "POST", "PUT", "PATCH", "DELETE"].contains(&m) && p.starts_with('/') && !p.contains(' '))).collect()
}

#[test]
fn the_surface_knows_exactly_what_works_away() {
    let text = std::fs::read_to_string(js().join("core/basis.js")).unwrap();
    let list = text.split_once("const FAR = {").unwrap().1.split_once("\n};").unwrap().0;
    let (sehen, rest) = list.split_once("aendern:").unwrap();
    let (aendern, besitzer) = rest.split_once("besitzer:").unwrap();
    for (teil, recht) in [(sehen, Recht::Ansehen), (aendern, Recht::Aendern), (besitzer, Recht::Besitzer)] {
        let mut hier = wege(teil);
        // Die Oberfläche schneidet bei alten Rahmen so viele Wege hinten ab.
        let neue = ROUTEN.iter().filter(|r| r.recht == recht && r.seit > 1);
        assert!(hier[hier.len() - neue.clone().count()..].iter().eq(neue.clone().map(|r| format!("{} {}", r.methode, r.pfad)).collect::<Vec<_>>().iter()), "{recht:?}");
        // Je Stand, den ein alter Rahmen haben kann: So viele fehlen ihm.
        let fehlen: Vec<String> = (1..eink_tunnel::routen::WEGE).map(|stand| ROUTEN.iter().filter(|r| r.recht == recht && r.seit > stand).count().to_string()).collect();
        assert!(text.contains(&format!("{}: [{}]", format!("{recht:?}").to_lowercase(), fehlen.join(", "))), "NEU: {recht:?} {fehlen:?}");
        let dort: Vec<String> = ROUTEN.iter().filter(|r| r.recht == recht).map(|r| format!("{} {}", r.methode, r.pfad)).collect();
        let mut dort: Vec<&str> = dort.iter().map(String::as_str).collect();
        hier.sort_unstable();
        dort.sort_unstable();
        assert_eq!(hier, dort, "{recht:?}");
    }
}

/// Ohne Form käme die Antwort in der Oberfläche als `null` an.
#[test]
fn every_open_way_has_a_shape() {
    let text = std::fs::read_to_string(js().join("core/shape.js")).unwrap();
    // Hier liest die Oberfläche unterwegs die Antwort nicht.
    const OHNE: [&str; 7] = [
        "POST /api/trash/{f}/restore", "DELETE /api/designs/{id}", "DELETE /api/templates/{id}",
        "POST /api/page-folders/move", "DELETE /api/page-folders/{id}", "DELETE /api/albums/{id}", "POST /api/device/restart",
    ];
    for r in ROUTEN.iter().filter(|r| !OHNE.contains(&format!("{} {}", r.methode, r.pfad).as_str()) && r.inhalt == eink_tunnel::routen::Inhalt::Json) {
        let pfad: Vec<&str> = r.pfad.split('/').map(|t| if t.starts_with('{') { "{f}" } else { t }).collect();
        let weg = format!("{} {}'", r.methode, pfad.join("/"));
        assert!(text.contains(&format!("'{weg}")), "{weg}");
    }
}

/// Bilder brauchen unterwegs `at()` davor, sonst bleiben sie leer.
#[test]
fn every_picture_address_goes_through_at() {
    let mut offen: Vec<_> = ["core", "photos", "plan", "pages", "diashow"].map(|d| js().join(d)).into();
    while let Some(p) = offen.pop() {
        if p.is_dir() {
            offen.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()).filter(|p| !p.ends_with(".test")));
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        for anfang in ["src: `/api/", "src: '/api/", "src: `/image/", "bild: `/api/", "src: url`/api/"] {
            assert!(!text.contains(anfang), "{}: {anfang}", p.display());
        }
    }
}

/// Ein Tippfehler in `can('…')` ließe einen Knopf unterwegs still verschwinden.
#[test]
fn every_question_names_a_real_route() {
    let router = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/api/mod.rs")).unwrap() + include_str!("../frames.rs");
    let (mut offen, mut zahl) = (vec![js()], 0);
    while let Some(p) = offen.pop() {
        if p.is_dir() {
            offen.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        for frage in text.split("can('").skip(1) {
            let weg = frage.split('\'').next().unwrap();
            let (methode, pfad) = weg.split_once(' ').unwrap_or_else(|| panic!("{}: {weg}", p.display()));
            // Vom Pfad bis zur nächsten Route stehen seine Methoden.
            let teil = router.split_once(&format!("\"{pfad}\"")).unwrap_or_else(|| panic!("{}: {weg}", p.display())).1;
            let teil = teil.split(".route(").next().unwrap();
            assert!(teil.contains(&format!("{}(", methode.to_lowercase())), "{}: {weg}", p.display());
            zahl += 1;
        }
    }
    assert!(zahl > 20, "nur {zahl} Fragen gefunden");
}
