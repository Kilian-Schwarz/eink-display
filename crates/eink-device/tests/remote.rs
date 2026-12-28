//! Fernzugriff gegen die Attrappe des Helfers.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use eink_core::RemoteProvider::*;
use eink_core::{RemotePort, RemoteProvider, RemoteRequest, RemoteState, RemoteStatus};
use eink_device::remote::fake::FakeHelper;
use eink_device::remote::{Interface, Job, Task};
use eink_device::Remote;

const KEY: &str = "ABCDEF12-3456-7890-ABCD-EF1234567890";

fn ask(provider: RemoteProvider) -> RemoteRequest {
    RemoteRequest { provider, server: String::new(), key: String::new(), config: String::new(), name: "Küche oben".into() }
}

fn setup() -> (FakeHelper, Remote) {
    let helper = FakeHelper::new();
    let remote = Remote::new(Box::new(helper.clone()));
    (helper, remote)
}

fn until(remote: &Remote, what: impl Fn(&RemoteStatus) -> bool) -> RemoteStatus {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let s = remote.status().unwrap();
        if what(&s) {
            return s;
        }
        assert!(Instant::now() < end, "{s:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn idle(remote: &Remote) -> RemoteStatus {
    until(remote, |s| !matches!(s.state, RemoteState::Working | RemoteState::Login))
}

fn names(helper: &FakeHelper) -> Vec<&'static str> {
    helper.edit(|s| s.runs.iter().map(|r| r.0).collect())
}

#[test]
fn installs_connects_disconnects_and_removes() {
    for (p, id, host) in [(Netbird, "netbird", "kueche.netbird.cloud"), (Tailscale, "tailscale", "kueche.tail1234.ts.net")] {
        let (helper, remote) = setup();
        assert_eq!(remote.status().unwrap(), RemoteStatus { available: true, ..RemoteStatus::default() });
        remote.connect(RemoteRequest { key: format!(" {KEY}\n"), server: "https://vpn.example.org:8443/".into(), ..ask(p) }).unwrap();
        let s = idle(&remote);
        assert_eq!((s.state, s.managed, s.provider), (RemoteState::Connected, true, Some(p)));
        assert_eq!(s.address, Some(IpAddr::from([100, 90, 1, 2])));
        assert_eq!(s.name.as_deref(), Some(host));
        assert_eq!(s.expires.is_some(), p == Tailscale);
        helper.edit(|s| {
            assert_eq!(s.runs[0], (if p == Netbird { "netbird-install" } else { "tailscale-install" }, None), "noch ohne Schlüssel");
            let given = s.runs[1].1.clone().unwrap();
            assert_eq!(given, format!("name=kueche-oben\nserver=https://vpn.example.org:8443\nkey={KEY}\n"));
            assert_eq!(s.request, None, "nichts bleibt liegen");
        });
        remote.disconnect().unwrap();
        assert_eq!(idle(&remote).state, RemoteState::Off);
        remote.connect(ask(p)).unwrap();
        assert_eq!(idle(&remote).state, RemoteState::Connected);
        remote.remove().unwrap();
        assert_eq!(idle(&remote).state, RemoteState::None);
        let want = ["install", "connect", "disconnect", "connect", "remove"].map(|t| format!("{id}-{t}"));
        assert_eq!(names(&helper), want);
    }
}

#[test]
fn login_link_appears_and_can_be_cancelled() {
    let (helper, remote) = setup();
    helper.edit(|s| s.login = Some("https://login.example.org/a/1".into()));
    remote.connect(ask(Tailscale)).unwrap();
    let s = until(&remote, |s| s.state == RemoteState::Login);
    assert_eq!(s.login_url.as_deref(), Some("https://login.example.org/a/1"));
    assert_eq!(remote.connect(ask(Tailscale)).unwrap_err().code, "busy");
    assert_eq!(remote.remove().unwrap_err().status, 409);
    remote.disconnect().unwrap();
    let s = idle(&remote);
    assert_eq!((s.state, s.problem, s.login_url), (RemoteState::Off, None, None));

    remote.connect(ask(Tailscale)).unwrap();
    until(&remote, |s| s.state == RemoteState::Login);
    helper.proceed();
    assert_eq!(idle(&remote).state, RemoteState::Connected);
}

#[test]
fn never_hands_out_a_link_that_is_not_https() {
    let (helper, remote) = setup();
    helper.edit(|s| s.login = Some("javascript:alert(1)".into()));
    remote.connect(ask(Netbird)).unwrap();
    until(&remote, |s| s.step.is_some());
    let s = remote.status().unwrap();
    assert_eq!((s.state, s.login_url), (RemoteState::Working, None));
    helper.proceed();
    idle(&remote);
}

#[test]
fn failures_are_explained() {
    for (job, code) in [
        ("netbird-install", "no_internet"),
        ("netbird-install", "signature"),
        ("netbird-install", "space"),
        ("netbird-install", "install_failed"),
        ("netbird-connect", "bad_key"),
        ("netbird-connect", "key_expired"),
        ("netbird-connect", "login_timeout"),
        ("netbird-connect", "network"),
        ("netbird-connect", "clash"),
    ] {
        let (helper, remote) = setup();
        helper.edit(|s| s.fail.insert(job, code));
        remote.connect(RemoteRequest { key: KEY.into(), ..ask(Netbird) }).unwrap();
        let p = idle(&remote).problem.expect(code);
        assert_eq!(p.code, code);
        assert!(!p.message.de.starts_with("Das hat nicht geklappt"), "{code} ohne eigenen Text");
        assert_eq!(names(&helper).len(), if job == "netbird-install" { 1 } else { 2 }, "bricht ab");
        assert!(helper.edit(|s| s.request.is_none()));
        // Der nächste Versuch räumt die Meldung weg.
        helper.edit(|s| s.fail.clear());
        remote.connect(ask(Netbird)).unwrap();
        assert_eq!(idle(&remote).problem, None);
    }
    let (helper, remote) = setup();
    helper.edit(|s| s.refuse = true);
    remote.connect(ask(Netbird)).unwrap();
    assert_eq!(idle(&remote).problem.unwrap().code, "refused", "fehlende Rechte bleiben nicht stumm");
}

#[test]
fn foreign_installation_is_only_shown() {
    let (helper, remote) = setup();
    helper.set(Netbird, "fremd", true);
    let s = remote.status().unwrap();
    assert_eq!((s.state, s.managed, s.provider), (RemoteState::Connected, false, Some(Netbird)));
    for r in [remote.connect(ask(Netbird)), remote.connect(ask(Tailscale)), remote.disconnect(), remote.remove()] {
        assert_eq!(r.unwrap_err().code, "foreign");
    }
    assert!(names(&helper).is_empty());
}

#[test]
fn without_the_helper_the_interface_is_proof_enough() {
    let (helper, remote) = setup();
    let card = |name: &str, ip: [u8; 4], tunnel| Interface { name: name.into(), address: ip.into(), prefix: 24, tunnel };
    helper.edit(|s| {
        s.available = false;
        s.interfaces = vec![card("wlan0", [192, 168, 1, 5], false), card("wt0", [100, 90, 1, 2], true)];
    });
    let s = remote.status().unwrap();
    assert_eq!((s.available, s.managed, s.state), (false, false, RemoteState::Connected));
    assert_eq!(remote.connect(ask(Netbird)).unwrap_err().code, "not_available");
    assert!(remote.over_tunnel([100, 90, 1, 2].into()));
    assert!(!remote.over_tunnel([192, 168, 1, 5].into()));
    assert!(!remote.over_tunnel([100, 90, 1, 3].into()));
}

#[test]
fn one_provider_at_a_time() {
    let (helper, remote) = setup();
    helper.set(Netbird, "eigen", false);
    assert_eq!(remote.connect(ask(Tailscale)).unwrap_err().code, "other");
}

#[test]
fn knows_exactly_the_own_name() {
    let (helper, remote) = setup();
    helper.set(Tailscale, "eigen", true);
    assert!(!remote.knows_host("kueche.tail1234.ts.net"), "erst nach der Abfrage");
    remote.learn_names();
    assert!(remote.knows_host("Kueche.tail1234.ts.net."));
    for other in ["flur.tail1234.ts.net", "tail1234.ts.net", "x.kueche.tail1234.ts.net", ""] {
        assert!(!remote.knows_host(other), "{other}");
    }
}

#[test]
fn nothing_dangerous_reaches_the_helper() {
    let (helper, remote) = setup();
    let line = "a\nkey=x";
    for server in ["http://vpn.example.org", "https://", "https://a b", "https://a.de/$(id)", "https://a.de;id", "--help", "https://-a.de", "https://a.de:99999", "https://nutzer@a.de", "https://a.de?x", line] {
        let r = remote.connect(RemoteRequest { server: server.into(), ..ask(Netbird) });
        assert_eq!(r.unwrap_err().status, 400, "{server}");
    }
    for key in ["kurz", "--management-url=https://x", "abc defgh", "`id`12345678", "$(id)12345678", "abcdefgh\nserver=x", &"a".repeat(300)] {
        for p in [Netbird, Tailscale] {
            assert_eq!(remote.connect(RemoteRequest { key: key.into(), ..ask(p) }).unwrap_err().status, 400, "{key}");
        }
    }
    let admin = RemoteRequest { key: "tskey-api-abcdefgh-ijklmnop".into(), ..ask(Tailscale) };
    assert!(remote.connect(admin).unwrap_err().message.de.contains("Auth key"));
    assert!(names(&helper).is_empty());

    // Der Gerätename kommt aus den Einstellungen und wird immer umgeschrieben.
    remote.connect(RemoteRequest { name: "$(id); x\nkey=b".into(), ..ask(Netbird) }).unwrap();
    idle(&remote);
    assert_eq!(helper.edit(|s| s.runs[1].1.clone()).unwrap(), "name=id-x-key-b\n");
}

#[test]
fn wireguard_from_a_file() {
    let (helper, remote) = setup();
    let k = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    let config = format!("[Interface]\nPrivateKey={k}\nAddress=10.8.0.2/24\nPostUp=reboot\n[Peer]\nPublicKey={k}\nAllowedIPs=10.8.0.0/24\nEndpoint=vpn.example.org:51820\n");
    remote.connect(RemoteRequest { config, ..ask(Wireguard) }).unwrap();
    let s = idle(&remote);
    assert_eq!((s.state, s.address, s.answered), (RemoteState::Connected, Some([10, 8, 0, 2].into()), Some(true)));
    helper.edit(|s| {
        assert_eq!(s.runs.len(), 1);
        let given = s.runs[0].1.clone().unwrap();
        assert!(given.lines().all(|l| l.starts_with("wg=")) && !given.contains("reboot"));
    });
}

#[test]
fn reads_the_real_interfaces() {
    let all = eink_device::remote::net::interfaces();
    assert!(all.iter().all(|i| !i.address.is_loopback() && i.prefix <= 128));
}

#[test]
fn open_pages_do_not_keep_the_system_busy() {
    let (helper, remote) = setup();
    helper.set(Netbird, "eigen", true);
    for _ in 0..50 {
        assert_eq!(remote.status().unwrap().state, RemoteState::Connected);
    }
    assert_eq!(helper.edit(|s| s.asked), 1, "höchstens eine Frage in zehn Sekunden");
}

/// Der Webdienst wählt nur aus festen Aufträgen. polkit und der Helfer kennen
/// genau dieselben.
#[test]
fn only_fixed_jobs_exist() {
    let pack = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/fernzugriff");
    let mut jobs = vec![Job::Status.name()];
    for p in [Netbird, Tailscale, Wireguard] {
        jobs.extend([Task::Install, Task::Connect, Task::Disconnect, Task::Remove].map(|t| Job::Change(p, t).name()));
    }
    jobs.sort_unstable();
    jobs.dedup();
    assert_eq!(jobs.len(), 12);

    let rules = std::fs::read_to_string(pack.join("51-eink-fernzugriff.rules")).unwrap();
    let start = rules.split_once("var start = [").unwrap().1.split_once(']').unwrap().0;
    let mut allowed: Vec<_> = start.split('"').skip(1).step_by(2).collect();
    allowed.sort_unstable();
    assert_eq!(allowed, jobs);

    let script = std::fs::read_to_string(pack.join("eink-fernzugriff")).unwrap();
    let known = script.split_once("\nstatus | pruefen").unwrap().1.split_once(')').unwrap().0;
    let known: Vec<_> = known.split(['|', '\\']).map(str::trim).filter(|j| !j.is_empty()).collect();
    assert!(jobs.iter().all(|j| *j == "status" || known.contains(j)) && known.len() == 11, "{known:?}");
    assert!(!script.contains("eval "), "Angaben werden nie ausgeführt");
}
