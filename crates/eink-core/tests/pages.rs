//! `pages.json`: Ordner für Seiten.

use std::path::PathBuf;

use eink_core::{Canvas, Store, StoreError};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("eink-pages-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn page(s: &Store, name: &str) -> String {
    let now = "2027-03-01T08:00:00Z".parse().unwrap();
    s.create_design(name, Vec::new(), Canvas::default(), now).unwrap().id
}

#[test]
fn folders_move_rename_and_delete_keep_every_page() {
    let d = dir("ablauf");
    let s = Store::open(&d).unwrap();
    assert!(s.page_book().folders.is_empty());
    assert!(!d.join("pages.json").exists(), "erst beim ersten Schreiben");
    let (a, b) = (page(&s, "A"), page(&s, "B"));
    let old = s.create_folder("Alt", &[a.clone(), "gibt-es-nicht".into()]).unwrap();
    assert_eq!(s.page_book().pages.len(), 1);
    assert_eq!(s.create_folder("alt", &[]), Err(StoreError::Conflict));
    let other = s.create_folder("Feste", &[]).unwrap();

    // Höchstens ein Ordner je Seite.
    let moved = s.move_pages(&[a.clone(), b.clone()], Some(&other.id)).unwrap();
    assert_eq!(moved, [a.clone(), b.clone()]);
    assert_eq!(s.page_book().folder_of(&a), Some(other.id.as_str()));
    assert_eq!(s.move_pages(std::slice::from_ref(&a), Some("f-weg")), Err(StoreError::NotFound));
    s.move_pages(std::slice::from_ref(&a), None).unwrap();
    assert_eq!(s.page_book().folder_of(&a), None);

    assert_eq!(s.rename_folder(&other.id, "ALT"), Err(StoreError::Conflict));
    assert_eq!(s.rename_folder(&old.id, "ALT").unwrap().name, "ALT");
    s.delete_folder(&other.id).unwrap();
    assert_eq!(s.page_book().folder_of(&b), None);
    assert!(s.design(&a).is_ok() && s.design(&b).is_ok());
    assert_eq!(s.delete_folder(&other.id), Err(StoreError::NotFound));

    s.move_pages(std::slice::from_ref(&b), Some(&old.id)).unwrap();
    let reopened = Store::open(&d).unwrap();
    assert_eq!(reopened.page_book(), s.page_book());
    reopened.forget_page(&b).unwrap();
    assert!(reopened.page_book().pages.is_empty());
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn broken_newer_or_dangling_file_does_no_harm() {
    let d = dir("kaputt");
    std::fs::write(d.join("pages.json"), "{halb").unwrap();
    let s = Store::open(&d).unwrap();
    assert!(s.page_book().folders.is_empty());
    assert!(s.problems().iter().any(|p| p.de.contains("pages.json")));
    s.create_folder("Neu", &[]).unwrap();

    // Verweise auf gelöschte Seiten und Ordner gelten nicht, fremde Felder bleiben.
    std::fs::write(
        d.join("pages.json"),
        r#"{"version":1,"folders":[{"id":"f-1","name":"Alt","farbe":"rot"}],"pages":{"weg":"f-1","x":"f-9"},"spaeter":7}"#,
    )
    .unwrap();
    let s = Store::open(&d).unwrap();
    assert_eq!(s.page_book().folder_of("x"), None);
    s.rename_folder("f-1", "Älteres").unwrap();
    let text = std::fs::read_to_string(d.join("pages.json")).unwrap();
    assert!(text.contains("farbe") && text.contains("spaeter"));

    std::fs::write(d.join("pages.json"), r#"{"version":9,"folders":[]}"#).unwrap();
    let s = Store::open(&d).unwrap();
    assert!(matches!(s.create_folder("Nein", &[]), Err(StoreError::Io(_))));
    std::fs::remove_dir_all(d).unwrap();
}
