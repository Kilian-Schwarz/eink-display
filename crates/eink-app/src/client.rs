//! `eink client`: holt fertige Bilder von einem Server und zeigt sie.

use std::time::{Duration, Instant};

use eink_core::settings::DISPLAY_7IN3_E;
use eink_core::{PanelError, PanelMode, Rect, Refreshed, Rendered};

use crate::decide::{decide, Decision, Shown, WearNow};
use crate::panel::{unpack, How, PanelPort};

/// Gehalten, solange das Panel arbeitet. Wer beendet, wartet darauf.
pub static PANEL: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub struct Options {
    pub server: String,
    pub token: String,
}

struct Answer {
    rendered: Rendered,
    etag: String,
    next: Duration,
}

pub struct Client<P> {
    port: P,
    agent: ureq::Agent,
    o: Options,
    mode: PanelMode,
    etag: Option<String>,
    shown: Option<eink_core::Frame>,
    partials: u32,
    full_at: Option<Instant>,
    partial_at: Option<Instant>,
    /// Pause, die der Server zuletzt genannt hat.
    pause: Duration,
}

impl<P: PanelPort> Client<P> {
    pub fn new(port: P, o: Options, mode: PanelMode) -> Self {
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let tls = ureq::tls::TlsConfig::builder()
            .unversioned_rustls_crypto_provider(std::sync::Arc::new(provider))
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(Duration::from_secs(90)))
            .http_status_as_error(false)
            .build()
            .new_agent();
        Client {
            port,
            agent,
            o,
            mode,
            etag: None,
            shown: None,
            partials: 0,
            full_at: None,
            partial_at: None,
            pause: Duration::from_secs(300),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.o.server.trim_end_matches('/'))
    }

    fn get(&self) -> Result<Option<Answer>, String> {
        let mode = serde_json::to_value(self.mode).map_err(|e| e.to_string())?;
        let url = self.url(&format!("/api/frame?mode={}", mode.as_str().unwrap_or("mono")));
        let mut req = self.agent.get(url).header("x-client-token", &self.o.token);
        if let Some(tag) = &self.etag {
            req = req.header("if-none-match", tag);
        }
        let mut res = req.call().map_err(|e| e.to_string())?;
        if res.status() == 304 {
            return Ok(None);
        }
        if res.status() != 200 {
            return Err(format!("Server antwortet mit {}", res.status()));
        }
        let head = |name: &str| {
            res.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string()
        };
        let live: Vec<Rect> = serde_json::from_str(&head("x-eink-live")).unwrap_or_default();
        let next = Duration::from_secs(head("x-eink-next").parse().unwrap_or(300).clamp(60, 900));
        let etag = head("etag");
        let got: PanelMode = serde_json::from_value(head("x-eink-mode").into()).map_err(|e| e.to_string())?;
        let bytes = res.body_mut().with_config().limit(1 << 20).read_to_vec().map_err(|e| e.to_string())?;
        let frame = unpack(got, 800, 480, &bytes).ok_or("Bild hat eine falsche Länge")?;
        let rendered = Rendered { frame, boxes: vec![], valid_until: None, used: vec![], live, data: vec![], photos: vec![], still: None, cells: vec![] };
        Ok(Some(Answer { rendered, etag, next }))
    }

    /// Ein Durchlauf; liefert die Pause bis zum nächsten.
    pub fn step(&mut self) -> Result<Duration, String> {
        let Some(a) = self.get()? else { return Ok(self.pause) };
        self.pause = a.next;
        let wear = WearNow {
            partials_since_full: self.partials,
            since_full: self.full_at.map(|t| t.elapsed()),
            since_partial: self.partial_at.map(|t| t.elapsed()),
        };
        let limits = self.port.limits(a.rendered.frame.mode);
        let how = match decide(self.shown.as_ref().map(Shown::plain), &a.rendered, &wear, &limits, false) {
            Decision::Nothing => {
                self.etag = Some(a.etag);
                return Ok(a.next);
            }
            Decision::Wait(d) => return Ok(d),
            Decision::Hold => return Ok(a.next),
            Decision::Partial { rects, .. } => How::Partial(rects),
            Decision::Full(_) => How::Full,
        };
        let done = {
            let _busy = crate::engine::lock(&PANEL);
            self.port.show(&a.rendered.frame, how, false)
        };
        match done {
            Ok(Refreshed::Full) => {
                self.partials = 0;
                self.full_at = Some(Instant::now());
            }
            Ok(Refreshed::Partial(_)) => {
                self.partials += 1;
                self.partial_at = Some(Instant::now());
            }
            Err(PanelError::TooSoon(d)) => return Ok(d),
            Err(e) => {
                self.shown = None;
                return Err(e.to_string());
            }
        }
        self.shown = Some(a.rendered.frame);
        self.etag = Some(a.etag);
        let beat = self
            .agent
            .post(self.url("/api/client_heartbeat"))
            .header("x-client-token", &self.o.token)
            .header("content-type", "application/json")
            .send(r#"{"status":"refreshed"}"#);
        if let Err(e) = beat {
            log::warn!("Rückmeldung an den Server: {e}");
        }
        Ok(a.next)
    }

    pub fn run(mut self) -> ! {
        let mut failures = 0u32;
        loop {
            let pause = match self.step() {
                Ok(d) => {
                    failures = 0;
                    d
                }
                Err(e) => {
                    failures += 1;
                    log::warn!("{e}");
                    Duration::from_secs(60 * u64::from(failures.min(15)))
                }
            };
            std::thread::sleep(pause);
        }
    }
}

/// Modus, um den der Client bittet.
pub fn mode(display_type: &str, gray: bool) -> PanelMode {
    match (display_type, gray) {
        (DISPLAY_7IN3_E, _) => PanelMode::Color6,
        (_, true) => PanelMode::Gray4,
        _ => PanelMode::Mono,
    }
}
