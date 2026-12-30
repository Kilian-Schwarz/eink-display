use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use eink_device::remote::fake::FakeHelper;
use eink_core::ports::{FakeDisplay, FakeLookup};

use super::device::TestDevice;
use eink_core::testing::{FakeClock, FakeEngine};
use eink_core::{Frame, FrameCard, Frames, Keep, Look, MirrorWish, PairRequest, PairResponse, Pairing, PanelMode, PeerError, Peers, Shelf, Store, Take};
use serde_json::{json, Value};

use crate::{AppState, Config};

pub const PASSWORD: &str = "geheim-und-lang";

pub fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/api")
}

pub fn fixture(name: &str) -> Value {
    serde_json::from_slice(&std::fs::read(fixtures().join(name)).unwrap()).unwrap()
}

pub fn png(w: u32, h: u32, level: u8) -> Vec<u8> {
    Frame::filled(w, h, PanelMode::Mono, level).to_png(Look::Nominal)
}

pub struct Setup {
    pub config: Config,
    pub password: bool,
    /// Bestand aus den Fixtures anlegen.
    pub seed: bool,
    /// 0: irgendein freier.
    pub port: u16,
}

impl Default for Setup {
    fn default() -> Self {
        Setup {
            config: Config { bcrypt_cost: 4, ..Config::default() },
            password: true,
            seed: true,
            port: 0,
        }
    }
}

pub struct Server {
    pub addr: SocketAddr,
    pub store: Store,
    pub engine: Arc<FakeEngine>,
    pub device: Arc<TestDevice>,
    pub remote: FakeHelper,
    pub clock: Arc<FakeClock>,
    pub router: axum::Router,
    pub state: AppState,
    pub dir: PathBuf,
    pub cookie: String,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.stop.take());
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn seed(dir: &std::path::Path) {
    let designs = dir.join("designs");
    std::fs::create_dir_all(dir.join("designs/history/d-kueche")).unwrap();
    std::fs::create_dir_all(dir.join("uploaded_images/thumbs")).unwrap();
    std::fs::create_dir_all(dir.join("fonts")).unwrap();
    std::fs::create_dir_all(dir.join("trash")).unwrap();
    let mut kitchen = fixture("designs_d-kueche.json");
    kitchen["active"] = json!(true);
    std::fs::write(designs.join("d-kueche.json"), kitchen.to_string()).unwrap();
    let mut advent = kitchen.clone();
    advent["id"] = json!("d-advent");
    advent["name"] = json!("Advent");
    advent["active"] = json!(false);
    std::fs::write(designs.join("d-advent.json"), advent.to_string()).unwrap();
    std::fs::write(
        designs.join("history/d-kueche/2027-02-27T18-20-00.json"),
        fixture("designs_d-kueche_history_2027-02-27T18-20-00.json").to_string(),
    )
    .unwrap();
    for name in ["beispiel-1.jpg", "beispiel-2.png"] {
        std::fs::write(dir.join("uploaded_images").join(name), png(90, 60, 1)).unwrap();
        std::fs::write(dir.join("uploaded_images/thumbs").join(name), png(30, 20, 1)).unwrap();
    }
    std::fs::write(dir.join("trash/beispiel-3.jpg"), png(90, 60, 0)).unwrap();
    std::fs::write(dir.join("fonts/Handschrift.ttf"), b"\0\x01\0\0rest").unwrap();
    std::fs::write(
        dir.join("photos.json"),
        json!({
            "version": 1,
            "albums": [{ "id": "a-urlaub", "name": "Urlaub", "photos": ["beispiel-1.jpg"] }],
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.join("pages.json"),
        json!({
            "version": 1,
            "folders": [{ "id": "f-alt", "name": "Alt" }],
            "pages": { "d-advent": "f-alt" },
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(dir.join("schedule.json"), fixture("plan.json")["plan"].to_string()).unwrap();
    std::fs::write(
        dir.join("hass.json"),
        json!({ "base_url": "http://homeassistant.local:8123", "token": "streng-geheimes-token" })
            .to_string(),
    )
    .unwrap();
}

fn listen(inner: axum::Router, port: u16) -> (std::net::SocketAddr, tokio::sync::oneshot::Sender<()>) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        let runtime =
            tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            // Ohne sanftes Ende: Offene Testverbindungen sollen nicht warten lassen.
            let server = tokio::spawn(crate::serve(listener, inner, std::future::pending()));
            let _ = stopped.await;
            server.abort();
        });
    });
    (addr, stop)
}

impl Server {
    pub fn start(setup: Setup) -> Server {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("eink-web-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        if setup.seed {
            seed(&dir);
        }
        let store = Store::open(&dir).unwrap();
        if setup.password {
            store.set_auth_hash(&bcrypt::hash(PASSWORD, 4).unwrap(), false).unwrap();
        }
        let engine = Arc::new(FakeEngine::new());
        let device = Arc::new(TestDevice::default());
        let clock = Arc::new(FakeClock::at("2027-03-01T08:00:00Z"));
        let remote = FakeHelper::new();
        let state = AppState {
            store: store.clone(),
            engine: engine.clone(),
            clock: clock.clone(),
            config: Arc::new(setup.config),
            device: device.clone(),
            lookup: Arc::new(FakeLookup),
            display: Arc::new(FakeDisplay::default()),
            remote: Arc::new(eink_device::Remote::new(Box::new(remote.clone()))),
            zentrale: Arc::new(eink_core::FakeZentrale::default()),
            peers: Arc::new(eink_core::FakePeers::default()),
        };
        let router = crate::router(state.clone());
        let (addr, stop) = listen(router.clone(), setup.port);
        Server { addr, store, engine, device, remote, clock, dir, router, state, cookie: String::new(), stop: Some(stop) }
    }

    /// Neustart des Programms mit demselben Datenordner.
    pub fn reload(&mut self) {
        self.router = crate::router(self.state.clone());
        let (addr, stop) = listen(self.router.clone(), 0);
        (self.addr, self.stop) = (addr, Some(stop));
    }

    /// Mit Passwort und angemeldeter Sitzung.
    pub fn signed_in() -> Server {
        let mut s = Server::start(Setup::default());
        s.sign_in();
        s
    }

    pub fn sign_in(&mut self) {
        let r = self.send(Request::new("POST", "/api/auth/login").json(&json!({ "password": PASSWORD })));
        assert_eq!(r.status, 200, "{}", r.text());
        self.cookie = r.header("set-cookie").split(';').next().unwrap().to_string();
    }

    pub fn host(&self) -> String {
        self.addr.to_string()
    }

    pub fn connect(&self) -> TcpStream {
        let s = TcpStream::connect(self.addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(40))).unwrap();
        s
    }

    /// Sendet, was dasteht; Host, Länge und `Connection: close` kommen dazu.
    pub fn send(&self, r: Request) -> Response {
        let mut head = format!("{} {} HTTP/1.1\r\nConnection: close\r\n", r.method, r.path);
        if !r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
            head += &format!("Host: {}\r\n", self.host());
        }
        for (k, v) in &r.headers {
            head += &format!("{k}: {v}\r\n");
        }
        head += &format!("Content-Length: {}\r\n\r\n", r.body.len());
        let mut stream = self.connect();
        stream.write_all(head.as_bytes()).unwrap();
        // Bei abgelehnten Uploads schließt der Server, bevor alles gesendet ist.
        let _ = stream.write_all(&r.body);
        Response::read(&mut stream)
    }

    /// Mit Sitzung.
    pub fn authed(&self, method: &str, path: &str) -> Request {
        Request::new(method, path).header("Cookie", &self.cookie)
    }

    pub fn get(&self, path: &str) -> Response {
        self.send(self.authed("GET", path))
    }

    pub fn call(&self, method: &str, path: &str, body: Value) -> Response {
        self.send(self.authed(method, path).json(&body))
    }
}

pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn new(method: &str, path: &str) -> Self {
        Request { method: method.into(), path: path.into(), headers: Vec::new(), body: Vec::new() }
    }

    pub fn header(mut self, k: &str, v: &str) -> Self {
        if !v.is_empty() {
            self.headers.push((k.into(), v.into()));
        }
        self
    }

    pub fn json(mut self, v: &Value) -> Self {
        self.body = v.to_string().into_bytes();
        self.header("Content-Type", "application/json")
    }

    /// `parts`: Feldname, Dateiname (leer = Text), Inhalt.
    pub fn form(mut self, parts: &[(&str, &str, &[u8])]) -> Self {
        for (name, file, data) in parts {
            self.body.extend(b"--grenze\r\n");
            let file =
                if file.is_empty() { String::new() } else { format!("; filename=\"{file}\"") };
            self.body.extend(
                format!("Content-Disposition: form-data; name=\"{name}\"{file}\r\n\r\n").bytes(),
            );
            self.body.extend(*data);
            self.body.extend(b"\r\n");
        }
        self.body.extend(b"--grenze--\r\n");
        self.header("Content-Type", "multipart/form-data; boundary=grenze")
    }
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn read(stream: &mut TcpStream) -> Response {
        let mut all = Vec::new();
        let mut buf = [0; 8192];
        loop {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => all.extend_from_slice(&buf[..n]),
            }
        }
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").expect("keine Antwort");
        let head = String::from_utf8_lossy(&all[..end]).into_owned();
        let mut lines = head.lines();
        let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
        let headers: Vec<(String, String)> = lines
            .filter_map(|l| l.split_once(": "))
            .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
            .collect();
        let mut body = all[end + 4..].to_vec();
        if headers.iter().any(|(k, v)| k == "transfer-encoding" && v == "chunked") {
            let mut out = Vec::new();
            let mut rest = &body[..];
            while let Some(i) = rest.windows(2).position(|w| w == b"\r\n") {
                let n = usize::from_str_radix(std::str::from_utf8(&rest[..i]).unwrap(), 16).unwrap();
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&rest[i + 2..i + 2 + n]);
                rest = &rest[i + 4 + n..];
            }
            body = out;
        }
        Response { status, headers, body }
    }

    pub fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|(k, _)| k == name).map_or("", |(_, v)| v)
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|_| panic!("kein JSON: {}", self.text()))
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Ein Rahmen allein zu Hause. Mehr als seinen Namen und die leere Liste fragt hier niemand.
pub struct Alone;

macro_rules! unasked {
    ($(fn $name:ident($($arg:ty),*) $(-> $out:ty)?;)*) => {
        $(fn $name(&self, $(_: $arg),*) $(-> $out)? { unreachable!(stringify!($name)) })*
    };
}

impl Peers for Alone {
    fn own_host(&self) -> Option<String> {
        Some("kueche.local".into())
    }
    unasked! {
        fn hello() -> FrameCard;
        fn frames(bool) -> Frames;
        fn search() -> Vec<FrameCard>;
        fn pair(&str, bool) -> Result<Pairing, PeerError>;
        fn pair_code(&str) -> Result<Pairing, PeerError>;
        fn pair_keep(Keep) -> Result<Pairing, PeerError>;
        fn pair_cancel();
        fn renew();
        fn mirror(&str, MirrorWish) -> Result<(), PeerError>;
        fn unpair(&str) -> Result<(), PeerError>;
        fn restore_lost(u32) -> Result<(), PeerError>;
        fn dismiss_lost(u32) -> Result<(), PeerError>;
        fn leave();
        fn let_look(bool) -> Result<(), PeerError>;
        fn shelf(&str, &str, u32) -> Result<Shelf, PeerError>;
        fn shelf_images(&str, &str, &[String]) -> Result<Vec<(String, Vec<u8>)>, PeerError>;
        fn take(&str, &str, &[String], bool) -> Result<Take, PeerError>;
        fn take_state() -> Take;
        fn take_resume() -> Result<Take, PeerError>;
        fn take_stop() -> Take;
        fn take_undo() -> Result<Take, PeerError>;
        fn knows(&str) -> bool;
        fn on_pair(PairRequest) -> Result<PairResponse, PeerError>;
        fn on_message(&str, Vec<u8>) -> Result<Vec<u8>, PeerError>;
    }
}
