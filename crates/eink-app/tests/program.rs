//! Das fertige Programm: `serve`, `client` dagegen, SIGTERM mitten im Bild.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PAGE: &str = r##"{"id":"design_default","name":"Probe","version":2,"active":true,"keep_alive":false,"timestamp":"",
  "canvas":{"width":800,"height":480,"background":"#FFFFFF"},
  "elements":[{"id":"t","type":"text","x":20,"y":100,"width":700,"height":200,"rotation":0,"zIndex":1,"locked":false,"visible":true,
    "properties":{"text":"Guten Morgen","fontSize":72,"color":"#555555"}}]}"##;

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("eink-programm-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn start(args: &[&str], env: &[(&str, &str)]) -> Running {
    let mut c = Command::new(env!("CARGO_BIN_EXE_eink"));
    c.args(args).env_clear().env("TZ", "Europe/Berlin").stdin(Stdio::null());
    for (k, v) in env {
        c.env(k, v);
    }
    Running(c.spawn().unwrap())
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn wait_for(path: &Path) {
    let end = Instant::now() + Duration::from_secs(120);
    while !path.exists() {
        assert!(Instant::now() < end, "{} fehlt", path.display());
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn client_shows_the_picture_of_the_server() {
    let d = dir("client");
    let port = free_port().to_string();
    let (data, a, b) = (d.join("data"), format!("png:{}", d.join("a").display()), format!("png:{}", d.join("b").display()));
    // Eine leere Seite wäre in jedem Fall gleich.
    std::fs::create_dir_all(data.join("designs")).unwrap();
    std::fs::write(data.join("designs/design_default.json"), PAGE).unwrap();
    let _serve = start(
        &["serve", "--data", data.to_str().unwrap(), "--port", &port, "--panel", &a],
        &[("EINK_CLIENT_TOKEN", "probe-token")],
    );
    wait_for(&d.join("a/panel.png"));
    let url = format!("http://127.0.0.1:{port}");
    // Das gespielte Display des Servers kann vier Töne; der Client muss sie bestellen.
    let _client = start(&["client"], &[("EINK_SERVER_URL", &url), ("EINK_CLIENT_TOKEN", "probe-token"), ("EINK_PANEL", &b), ("EINK_PANEL_MODE", "gray4")]);
    wait_for(&d.join("b/panel.png"));
    let read = |p: &str| std::fs::read(d.join(p)).unwrap();
    assert!(read("a/panel.png") == read("b/panel.png"), "Bilder weichen ab");
    assert!(read("a/panel.png").len() > 3000, "die Seite ist leer");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn stop_during_a_refresh_lets_the_picture_finish() {
    let d = dir("stop");
    let port = free_port().to_string();
    let (data, a) = (d.join("data"), format!("png:{}", d.join("a").display()));
    let mut serve = start(
        &["serve", "--data", data.to_str().unwrap(), "--port", &port, "--panel", &a],
        &[("EINK_PNG_MS", "4000")],
    );
    wait_for(&d.join("a/0001-voll.png"));
    assert!(!d.join("a/panel.png").exists());
    let pid = serve.0.id().to_string();
    assert!(Command::new("kill").args(["-TERM", &pid]).status().unwrap().success());
    let status = serve.0.wait().unwrap();
    assert!(status.success(), "{status}");
    assert!(d.join("a/panel.png").exists(), "das Bild wurde abgebrochen");
    // Der Stand gehört zum fertigen Bild, der nächste Start zeichnet nicht neu.
    assert!(data.join("last_frame.bin").exists());
    let wear = std::fs::read_to_string(data.join("wear.json")).unwrap();
    assert!(wear.contains("\"clean\": true") || wear.contains("\"clean\":true"), "{wear}");
    let _ = std::fs::remove_dir_all(&d);
}
