//! The file the build reads. The same parser runs in `build.rs`.

#[path = "../update_config.rs"]
mod update_config;

use update_config::parse;

const HEAD: &str = "# comment\napp = eink\ncomponent = device\nupdate = https://update.example\n";

fn with(keys: usize) -> String {
    (1..=keys).fold(HEAD.to_string(), |t, k| t + &format!("key = {}\n", format!("{k:02x}").repeat(32)))
}

#[test]
fn two_to_eight_keys() {
    for n in [2, 8] {
        let c = parse(&with(n)).unwrap();
        assert_eq!((c.keys.len(), c.keys[1]), (n, [2; 32]));
        assert_eq!((c.app.as_str(), c.component.as_str(), c.updates.len()), ("eink", "device", 1));
    }
    for n in [0, 1, 9] {
        assert_eq!(parse(&with(n)).unwrap_err(), format!("2 to 8 root keys are required, found {n}"));
    }
}

#[test]
fn a_key_only_once() {
    let text = with(2) + &format!("key = {}\n", "01".repeat(32));
    assert_eq!(parse(&text).unwrap_err(), "line 7: this key is there twice");
}

#[test]
fn mirrors_may_be_missing() {
    assert!(parse(&with(2)).unwrap().mirrors.is_empty());
    assert!(parse(&(with(2) + "mirror =\n")).unwrap().mirrors.is_empty());
    assert_eq!(parse(&(with(2) + "mirror = https://m.example\n")).unwrap().mirrors, ["https://m.example"]);
}

#[test]
fn a_broken_line_stops_the_build_and_names_the_line() {
    for bad in ["nonsense", "key = 12", "key = \u{e4}\u{e4}", "update = http://a.example", "update = https://a.example/", "other = 1", "app =", "update = https://a\"b"] {
        let e = parse(&(with(2) + bad + "\n")).unwrap_err();
        assert!(e.starts_with("line 7: "), "{bad}: {e}");
    }
    let zero = with(2) + &format!("key = {}\n", "0".repeat(64));
    assert!(parse(&zero).unwrap_err().contains("placeholder"));
}

#[test]
fn throwaway_files_are_recognised() {
    assert!(!parse(&with(2)).unwrap().is_example());
    let key = with(2) + "key = 98b740e2648cfac0da97afc362b6b3ebbf680781a77d5226a9a8532f0cfb199c\n";
    assert!(parse(&key).unwrap().is_example());
    assert!(parse(&(with(2) + "update = https://update.example.com\n")).unwrap().is_example());
}
