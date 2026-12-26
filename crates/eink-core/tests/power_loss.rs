//! Hartes Beenden mitten im Schreiben darf keine Datei beschädigen.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use eink_core::*;

mod common;
use common::{at, TempDir};

const CHILD: &str = "EINK_TEST_WRITER_DIR";

/// Kein eigener Test: Kindprozess von `kill_during_writes`, schreibt endlos.
#[test]
fn writer_process() {
    let Some(dir) = std::env::var_os(CHILD) else {
        return;
    };
    let store = Store::open(std::path::Path::new(&dir)).unwrap();
    let now = at("2027-01-01T00:00:00Z");
    let mut i = 0usize;
    loop {
        // Wechselnde Länge, damit halbe Dateien auffallen.
        let element: Element = serde_json::from_value(serde_json::json!({
            "id": "e", "type": "text", "properties": {"content": "x".repeat(i % 7 * 3000), "i": i}
        }))
        .unwrap();
        let patch = DesignPatch {
            elements: Some(vec![element]),
            ..Default::default()
        };
        store.update_design("design_default", patch, now).unwrap();
        store
            .edit_settings(|s| s.refresh_interval = 60 + i as i64)
            .unwrap();
        store
            .edit_prefs(|p| p.device_name = "n".repeat(i % 5 * 1000))
            .unwrap();
        let (mut plan, rev) = store.plan();
        plan.default = Some(Show::Design {
            id: "y".repeat(i % 3 * 2000),
        });
        store.set_plan(plan, &rev).unwrap();
        println!("\nrunde {i}");
        i += 1;
    }
}

#[test]
fn kill_during_writes() {
    let tmp = TempDir::new("strom");
    let exe = std::env::current_exe().unwrap();
    let begin = Instant::now();
    let (mut rounds, mut kills) = (0u32, 0u32);
    // Je Runde vier Dateien und ein Verlaufsstand.
    while rounds < 50 || kills < 25 {
        assert!(
            begin.elapsed() < Duration::from_secs(300),
            "{rounds} Runden, {kills} Abbrüche"
        );
        let mut child = Command::new(&exe)
            .args(["writer_process", "--exact", "--nocapture"])
            .env(CHILD, tmp.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok);
        // Nach einigen Runden und einem krummen Rest abbrechen.
        let wanted = 2 + kills % 3;
        let done = lines
            .by_ref()
            .filter(|l| l.starts_with("runde"))
            .take(wanted as usize)
            .count();
        std::thread::sleep(Duration::from_micros(u64::from(kills * 1777 % 20_000)));
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(done, wanted as usize, "Kindprozess schreibt nicht");
        rounds += wanted;
        kills += 1;

        for entry in walk(tmp.path()) {
            let bytes = std::fs::read(&entry).unwrap();
            serde_json::from_slice::<serde_json::Value>(&bytes)
                .unwrap_or_else(|e| panic!("{}: {e}", entry.display()));
        }
        let store = Store::open(tmp.path()).unwrap();
        assert!(store.problems().is_empty(), "{:?}", store.problems());
        assert_eq!(store.active_id().as_deref(), Some("design_default"));
    }
    println!("{} Schreibvorgänge, {kills} Abbrüche", rounds * 5);
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else if path.extension().is_some_and(|x| x == "json") {
            out.push(path);
        }
    }
    out
}
