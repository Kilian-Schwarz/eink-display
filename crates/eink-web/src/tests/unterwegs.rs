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
    let (sehen, aendern) = list.split_once("aendern:").unwrap();
    for (teil, recht) in [(sehen, Recht::Ansehen), (aendern, Recht::Aendern)] {
        let mut hier = wege(teil);
        let dort: Vec<String> = ROUTEN.iter().filter(|r| r.recht == recht).map(|r| format!("{} {}", r.methode, r.pfad)).collect();
        let mut dort: Vec<&str> = dort.iter().map(String::as_str).collect();
        hier.sort_unstable();
        dort.sort_unstable();
        assert_eq!(hier, dort, "{recht:?}");
    }
}

/// Ein Tippfehler in `can('…')` ließe einen Knopf unterwegs still verschwinden.
#[test]
fn every_question_names_a_real_route() {
    let router = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/api/mod.rs")).unwrap();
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
