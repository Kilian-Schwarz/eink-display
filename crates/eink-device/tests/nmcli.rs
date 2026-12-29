//! `NmCli` gegen Aufzeichnungen. UNGEPRÜFT AM GERÄT: Die Ausgaben sind aus den
//! Quellen von NetworkManager 1.42.4 und 1.52.1 hergeleitet (`utils.c`,
//! `devices.c`, `connections.c`, `nm-client-utils.c`), nicht mitgeschnitten.

mod common;

use std::ffi::OsString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{login, TempDir};
use eink_core::{ConnectError, Credentials, NetMode};
use eink_device::nmcli::*;
use eink_device::setup::{NEEDS_USER, WEP_ONLY, WPA3_ONLY};
use eink_device::NetControl;

#[derive(Default)]
struct State {
    /// Teil des Aufrufs, Antwort. Die erste passende gilt und bleibt.
    answers: Vec<(&'static str, Output)>,
    /// Zeilen des Beobachters beim nächsten `connection up`.
    states: Vec<&'static str>,
    calls: Vec<Vec<OsString>>,
    /// Inhalt und Rechte der Passwortdatei während des Aufrufs.
    secrets: Vec<(String, u32)>,
}

#[derive(Clone, Default)]
struct Tape(Arc<Mutex<State>>);

fn yes(out: &str) -> Output {
    Output { code: 0, out: out.into(), err: String::new() }
}

fn no(code: i32, err: &str) -> Output {
    Output { code, out: vec![], err: err.into() }
}

impl Tape {
    fn on(&self, part: &'static str, o: Output) {
        self.0.lock().unwrap().answers.insert(0, (part, o));
    }
    fn calls(&self) -> Vec<String> {
        self.0.lock().unwrap().calls.iter().map(|c| shown(c)).collect()
    }
}

impl Exec for Tape {
    fn run(&mut self, args: &[OsString], _: Duration) -> io::Result<Output> {
        let mut s = self.0.lock().unwrap();
        s.calls.push(args.to_vec());
        let call = shown(args);
        Ok(s.answers.iter().find(|a| call.contains(a.0)).map(|a| a.1.clone()).unwrap_or_default())
    }

    fn watch(
        &mut self,
        args: &[OsString],
        _: &str,
        limit: Duration,
        stop: &mut dyn FnMut(&str) -> bool,
    ) -> io::Result<Option<Output>> {
        if let Some(i) = args.iter().position(|a| a == "passwd-file") {
            let path = std::path::Path::new(&args[i + 1]);
            let mode = std::fs::metadata(path)?.permissions().mode() & 0o777;
            let text = std::fs::read_to_string(path)?;
            self.0.lock().unwrap().secrets.push((text, mode));
        }
        let states = self.0.lock().unwrap().states.clone();
        if states.iter().any(|l| stop(l)) {
            self.0.lock().unwrap().calls.push(args.to_vec());
            return Ok(None);
        }
        self.run(args, limit).map(Some)
    }

    fn stations(&mut self, _: &str) -> Option<String> {
        Some("Station 02:00:00:00:00:01 (on wlan0)\n\tinactive time:\t10 ms\nStation 02:00:00:00:00:02 (on wlan0)\n".into())
    }

    fn pause(&mut self, _: Duration) {}
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02X}")).collect()
}

fn rig() -> (NmCli<Tape>, Tape, TempDir) {
    let dir = TempDir::new();
    let tape = Tape::default();
    let wifi = format!(
        "no:{}:80:WPA2\nno:{}:60:WPA2 WPA3\nno:{}:55:\nno:{}:50:WPA2 802.1X\nno:{}:40:WPA3\nno:{}:30:WEP\n",
        hex("Heimnetz"), hex("Büro: Gäste \\ 2"), hex("Offen"), hex("Firma"), hex("Neu3"), hex("Alt"),
    );
    tape.on("device wifi list", yes(Box::leak(wifi.into_boxed_str())));
    tape.on("device status", yes("wlan0:wifi:disconnected\nlo:loopback:connected (externally)\n"));
    tape.on("device show wlan0", yes(CONNECTED));
    let net = NmCli::with_exec(tape.clone(), "wlan0", &dir.0).unwrap();
    (net, tape, dir)
}

const CONNECTED: &str = "GENERAL.STATE:100 (connected)\nGENERAL.CONNECTION:eink: Heimnetz\nIP4.ADDRESS[1]:192.0.2.10/24\n";
const NEED: &str = "wlan0: connecting (need authentication)";
const CONFIG: &str = "wlan0: connecting (configuring)";

#[test]
fn splits_terse_lines() {
    assert_eq!(fields("a:b::d"), ["a", "b", "", "d"]);
    assert_eq!(fields(r"uuid:wifi:Caf\: \\ Küche:x"), ["uuid", "wifi", r"Caf: \ Küche", "x"]);
    assert_eq!(fields(""), [""]);
}

#[test]
fn wifi_names_survive_everything() {
    for name in ["Haus:Garten", "Müller & Söhne", "  Rand  ", r"a\:b", "Zeile\n2", "日本", "-t", "0x41"] {
        let seen = parse_wifi(&format!("yes:{}:71:WPA2\n", hex(name)));
        assert_eq!((seen[0].ssid().as_str(), seen[0].signal, seen[0].active), (name, 71, true));
    }
    // Latin-1 und verborgene Netze (leer oder nur Nullen).
    let seen = parse_wifi("no:4BFC636865:50:WPA2\nno::90:WPA2\nno:0000:90:WPA2\nMüll\n");
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].ssid(), "Küche");
}

#[test]
fn list_is_short_and_sorted() {
    let (a, b) = (hex("A"), hex("B"));
    let seen = parse_wifi(&format!("no:{a}:30:WPA2\nno:{b}:60:\nno:{a}:80:WPA2\nno:{}:99:WPA2\n", hex("Ich")));
    let list = to_list(&seen, Some("Ich"));
    assert_eq!(list.iter().map(|w| (w.ssid.as_str(), w.signal, w.secured)).collect::<Vec<_>>(),
        [("A", 80, true), ("B", 60, false)]);
}

#[test]
fn reads_device_state() {
    let d = parse_device(CONNECTED);
    assert_eq!((d.state, d.connection.as_str()), (100, "eink: Heimnetz"));
    assert_eq!(d.ip, Some([192, 0, 2, 10].into()));
    let d = parse_device("GENERAL.STATE:30 (disconnected)\nGENERAL.CONNECTION:\n");
    assert_eq!((d.state, d.ip), (30, None));
}

#[test]
fn profiles_by_last_use_without_our_own() {
    let out = "u1:802-11-wireless:100:preconfigured\nu2:802-11-wireless:300:eink\\: Haus\\:1\n\
               u3:802-3-ethernet:900:Kabel\nu4:802-11-wireless:0:eink-neu\nu5:802-11-wireless:50:eink-hotspot\n";
    let p = parse_profiles(out);
    assert_eq!(p.iter().map(|p| (p.uuid.as_str(), p.name.as_str())).collect::<Vec<_>>(),
        [("u2", "eink: Haus:1"), ("u1", "preconfigured")]);
}

#[test]
fn explains_errors() {
    let f = |s: &str| format!("Error: Connection activation failed: {s}\nHint: use 'journalctl -xe NM_CONNECTION=x + NM_DEVICE=wlan0' to get more details.\n");
    use ConnectError::*;
    for (code, err, want) in [
        (4, f("Secrets were required, but not provided"), WrongPassword),
        (4, f("The Wi-Fi network could not be found"), NotFound),
        (4, f("No suitable device found for this connection (device lo not available because device is strictly unmanaged)."),
         Other("Error: Connection activation failed: No suitable device found for this connection (device lo not available because device is strictly unmanaged).".into())),
        (4, f("Connection 'x' is not available on device wlan0 because no compatible access point found"), NotFound),
        (4, f("IP configuration could not be reserved (no available address, timeout, etc.)"), NoAddress),
        (4, f("802.1X supplicant took too long to authenticate"), Timeout),
        (3, "Error: Timeout expired (60 seconds)\n".into(), Timeout),
        (8, "Error: NetworkManager is not running.\n".into(), Other("Error: NetworkManager is not running.".into())),
    ] {
        assert_eq!(classify(code, &err), want, "{err}");
    }
}

#[test]
fn password_file_format() {
    let line = |p| secret_line(p).unwrap();
    assert_eq!(line("geheim:12#3"), "802-11-wireless-security.psk:geheim:12#3\n");
    assert_eq!(line(r"a\b\\c123"), "802-11-wireless-security.psk:a\\\\b\\\\\\\\c123\n");
    assert_eq!(line(" ab cd  "), "802-11-wireless-security.psk:\\040ab cd\\040\\040\n");
    assert_eq!(line("        "), format!("802-11-wireless-security.psk:{}\n", "\\040".repeat(8)));
    assert!(secret_line("zeile\numbruch").is_none());
}

#[test]
fn password_stays_out_of_the_process_list() {
    let (mut net, tape, dir) = rig();
    let ip = net.connect(&login("Heimnetz", "ganzgeheim")).unwrap();
    assert_eq!(ip.to_string(), "192.0.2.10");
    net.hotspot_start("Paper-Pictures-ab12", "hotspotgeheim", false).unwrap();
    for call in tape.calls() {
        assert!(!call.contains("geheim"), "{call}");
    }
    let secrets = tape.0.lock().unwrap().secrets.clone();
    assert_eq!(secrets.len(), 2);
    assert!(secrets.iter().all(|s| s.1 == 0o600));
    assert_eq!(secrets[0].0, "802-11-wireless-security.psk:ganzgeheim\n");
    let left: Vec<_> = std::fs::read_dir(&dir.0).unwrap().map(|f| f.unwrap().file_name()).collect();
    assert_eq!(left, ["hotspot-dhcp"], "Passwortdatei ist weg");
}

#[test]
fn connect_sends_the_exact_name() {
    let (mut net, tape, _dir) = rig();
    tape.on("UUID,TYPE,TIMESTAMP,NAME", yes("alt:802-11-wireless:5:eink\\: Büro\\: Gäste \\\\ 2\nfremd:802-11-wireless:9:preconfigured\n"));
    net.connect(&login("Büro: Gäste \\ 2", "ganzgeheim")).unwrap();
    let calls = tape.calls();
    let find = |part: &str| calls.iter().position(|c| c.contains(part)).unwrap_or_else(|| panic!("{part}: {calls:#?}"));
    let add = tape.0.lock().unwrap().calls[find("connection add")].clone();
    let at = add.iter().position(|a| a == "ssid").unwrap();
    assert_eq!(add[at + 1].as_bytes(), "Büro: Gäste \\ 2".as_bytes());
    assert!(calls[find("connection add")].contains("802-11-wireless.hidden no"));
    // Erst verbinden, dann behalten, dann den eigenen Vorgänger löschen, fremde nie.
    assert!(find("connection up") < find("connection modify") && find("connection modify") < find("delete uuid alt"));
    assert!(!calls.iter().any(|c| c.contains("delete uuid fremd")));
}

#[test]
fn unusual_bytes_reach_nmcli_unchanged() {
    let (mut net, tape, _dir) = rig();
    tape.on("device wifi list", yes("no:4BFC636865:50:WPA2\n"));
    assert_eq!(net.scan().unwrap()[0].ssid, "Küche");
    net.connect(&login("Küche", "ganzgeheim")).unwrap();
    let calls = tape.0.lock().unwrap().calls.clone();
    let add = calls.iter().find(|c| shown(c).contains("connection add")).unwrap();
    assert!(add.iter().any(|a| a.as_bytes() == b"K\xfcche"));
}

#[test]
fn wrong_password_ends_the_endless_question() {
    let (mut net, tape, dir) = rig();
    tape.0.lock().unwrap().states = vec![CONFIG, NEED, CONFIG, NEED, CONFIG, NEED];
    assert_eq!(net.connect(&login("Heimnetz", "ganzgeheim")), Err(ConnectError::WrongPassword));
    assert!(tape.calls().last().unwrap().ends_with("connection delete id eink-neu"));
    assert!(!tape.calls().iter().any(|c| c.contains("modify")), "nichts übernommen");
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);

    // Eine Ablehnung und dann Zeitablauf heißt auch: Passwort.
    tape.0.lock().unwrap().states = vec![NEED, CONFIG, NEED];
    tape.on("connection up", no(3, "Error: Timeout expired (60 seconds)\n"));
    assert_eq!(net.connect(&login("Heimnetz", "ganzgeheim")), Err(ConnectError::WrongPassword));
    tape.0.lock().unwrap().states = vec![NEED, CONFIG];
    assert_eq!(net.connect(&login("Heimnetz", "ganzgeheim")), Err(ConnectError::Timeout));
}

#[test]
fn networks_the_frame_cannot_use() {
    let (mut net, tape, _dir) = rig();
    let other = |s: &str| Err(ConnectError::Other(s.into()));
    assert_eq!(net.connect(&login("Firma", "ganzgeheim")), other(NEEDS_USER));
    assert_eq!(net.connect(&login("Alt", "ganzgeheim")), other(WEP_ONLY));
    assert!(!tape.calls().iter().any(|c| c.contains("connection up")));
    let open = Credentials { ssid: "Heimnetz".into(), password: None, hidden: false };
    assert_eq!(net.connect(&open), Err(ConnectError::WrongPassword));
    tape.on("connection up", no(4, "Error: Connection activation failed: x\n"));
    assert_eq!(net.connect(&login("Neu3", "ganzgeheim")), other(WPA3_ONLY));
}

#[test]
fn open_and_hidden_networks() {
    let (mut net, tape, _dir) = rig();
    net.connect(&Credentials { ssid: "Offen".into(), password: None, hidden: false }).unwrap();
    let calls = tape.calls();
    assert!(!calls.iter().any(|c| c.contains("key-mgmt") || c.contains("passwd-file")));
    // Von Hand eingetippt, nicht in der Liste.
    net.connect(&login("Verborgen", "ganzgeheim")).unwrap();
    assert!(tape.calls().iter().any(|c| c.contains("ssid Verborgen 802-11-wireless.hidden yes")));
}

#[test]
fn status_in_every_mode() {
    let (mut net, tape, _dir) = rig();
    tape.on("device wifi list", yes(Box::leak(format!("no:{}:80:WPA2\nyes:{}:64:WPA2\n", hex("X"), hex("Haus:1")).into_boxed_str())));
    let s = net.status().unwrap();
    assert_eq!((s.mode, s.ssid.as_deref(), s.signal), (NetMode::Online, Some("Haus:1"), Some(64)));
    net.hotspot_start("Paper-Pictures-ab12", "hotspotgeheim", false).unwrap();
    tape.on("device show wlan0", yes("GENERAL.STATE:100 (connected)\nGENERAL.CONNECTION:eink-hotspot\nIP4.ADDRESS[1]:10.42.0.1/24\n"));
    let s = net.status().unwrap();
    assert_eq!((s.mode, s.ssid.as_deref()), (NetMode::Hotspot, Some("Paper-Pictures-ab12")));
    tape.on("device show wlan0", yes("GENERAL.STATE:30 (disconnected)\nGENERAL.CONNECTION:\n"));
    assert_eq!(net.status().unwrap().mode, NetMode::Offline);
    tape.on("device status", yes("eth0:ethernet:connected\nwlan0:wifi:disconnected\n"));
    tape.on("device show eth0", yes("GENERAL.STATE:100 (connected)\nGENERAL.CONNECTION:Kabel\nIP4.ADDRESS[1]:192.0.2.30/24\n"));
    let s = net.status().unwrap();
    assert_eq!((s.mode, s.ip.unwrap().to_string().as_str()), (NetMode::Online, "192.0.2.30"));
    assert_eq!(net.hotspot_clients(), 2);
}

#[test]
fn hotspot_profile_is_reused() {
    let (mut net, tape, _dir) = rig();
    for _ in 0..3 {
        net.hotspot_start("Paper-Pictures-ab12", "hotspotgeheim", false).unwrap();
        net.hotspot_stop().unwrap();
    }
    let adds = tape.calls().iter().filter(|c| c.contains("connection add")).count();
    assert_eq!(adds, 1, "schont die Karte");
    tape.on("connection up", no(4, "Error: Connection activation failed: 802.1X supplicant took too long to authenticate\n"));
    assert!(net.hotspot_start("Paper-Pictures-ab12", "hotspotgeheim", false).is_err());
    tape.on("connection down", no(10, "Error: 'eink-hotspot' is not an active connection.\nError: no active connection provided."));
    net.hotspot_stop().unwrap();
}

#[test]
fn retry_known_stops_at_the_first_success() {
    let (mut net, tape, _dir) = rig();
    let off = yes("GENERAL.STATE:30 (disconnected)\nGENERAL.CONNECTION:\n");
    tape.on("device show wlan0", off);
    tape.on("UUID,TYPE,TIMESTAMP,NAME", yes("a:802-11-wireless:1:A\nb:802-11-wireless:9:B\nc:802-11-wireless:5:C\nd:802-11-wireless:0:D\n"));
    tape.on("connection up", no(4, "Error: x"));
    assert_eq!(net.retry_known().unwrap(), None);
    let ups: Vec<String> = tape.calls().into_iter().filter(|c| c.contains("connection up")).collect();
    assert_eq!(ups.len(), 3);
    assert!(ups[0].contains("uuid b") && ups[1].contains("uuid c") && ups[2].contains("uuid a"));
}

/// Die echte Ausführung mit einem nachgestellten Programm `nmcli`.
#[test]
fn runs_and_stops_real_processes() {
    let dir = TempDir::new();
    let script = dir.0.join("nmcli");
    std::fs::write(&script, "#!/bin/sh\n\
        if [ \"$1 $2\" = 'device monitor' ]; then\n\
          for i in 1 2 3; do sleep 1; echo \"$3: connecting (need authentication)\"; done; exec sleep 60\n\
        fi\n\
        [ \"$1\" = schnell ] && { echo \"$LC_ALL\"; echo Meldung >&2; exit 4; }\n\
        exec sleep 60\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    // Einziger Test, der PATH ändert; die anderen starten kein Programm.
    std::env::set_var("PATH", format!("{}:/bin:/usr/bin", dir.0.display()));
    let mut exec = RealExec;
    let long = Duration::from_secs(20);
    let o = exec.run(&["schnell".into()], long).unwrap();
    assert_eq!((o.code, o.out.as_slice(), o.err.as_str()), (4, &b"C.UTF-8\n"[..], "Meldung\n"));

    let begin = std::time::Instant::now();
    let late = exec.run(&["langsam".into()], Duration::from_millis(300)).unwrap_err();
    assert_eq!(late.kind(), io::ErrorKind::TimedOut);
    let mut asked = Asked::default();
    let ended = exec.watch(&["langsam".into()], "wlan0", long, &mut |l| asked.line(l)).unwrap();
    assert!(ended.is_none(), "nach der dritten Frage abgebrochen");
    assert!(begin.elapsed() < Duration::from_secs(12));
}

#[test]
fn own_hotspot_leaves_phones_their_mobile_data() {
    let (mut net, tape, dir) = rig();
    let file = dir.0.join("hotspot-dhcp");
    let name = format!("{}ab", "Kü".repeat(10));
    net.hotspot_start(&name, "hotspotgeheim", true).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text, "tag:!android,option:router\ntag:!android,option:dns-server\n");
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o644, "dnsmasq ist nicht root");
    let calls = tape.0.lock().unwrap().calls.clone();
    let add = calls.iter().find(|c| shown(c).contains("connection add")).unwrap();
    assert!(add.iter().any(|a| a.as_bytes() == name.as_bytes()), "32 Byte unverändert");
    net.hotspot_start(&name, "hotspotgeheim", false).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"", "Einrichtung: der Rahmen ist der einzige Weg");
}

#[test]
fn hotspot_channel_is_allowed_everywhere() {
    let used: std::collections::BTreeSet<u8> = (0..100).map(|i| hotspot_channel(&format!("Rahmen {i}"))).collect();
    assert_eq!(used.into_iter().collect::<Vec<_>>(), [1, 6, 11]);
    let (mut net, tape, _dir) = rig();
    net.hotspot_start("Rahmen", "hotspotgeheim", false).unwrap();
    let want = format!("802-11-wireless.band bg 802-11-wireless.channel {}", hotspot_channel("Rahmen"));
    assert!(tape.calls().iter().any(|c| c.contains(&want)));
}

#[test]
fn parks_and_releases_known_networks() {
    let (mut net, tape, _dir) = rig();
    tape.on("UUID,TYPE,TIMESTAMP,NAME", yes("a:802-11-wireless:1:A\nb:802-11-wireless:9:B\nk:802-3-ethernet:9:Kabel\nh:802-11-wireless:9:eink-hotspot\n"));
    tape.on("UUID,AUTOCONNECT", yes("a:yes\nb:no\nk:yes\nh:no\n"));
    let modified = |tape: &Tape| tape.calls().into_iter().filter(|c| c.contains("modify")).collect::<Vec<_>>();
    net.park_known(true).unwrap();
    assert_eq!(modified(&tape), ["connection modify uuid a connection.autoconnect no"], "nur das Nötige");
    net.park_known(false).unwrap();
    assert_eq!(modified(&tape)[1..], ["connection modify uuid b connection.autoconnect yes"]);
    tape.on("connection modify", no(1, "Error: x"));
    assert!(net.park_known(true).is_err());
}

#[test]
fn radio_comes_back_before_it_is_needed() {
    let (mut net, tape, _dir) = rig();
    net.radio_off().unwrap();
    net.scan().unwrap();
    net.radio_off().unwrap();
    net.retry_known().unwrap();
    net.radio_off().unwrap();
    net.connect(&login("Heimnetz", "ganzgeheim")).unwrap();
    let calls = tape.calls();
    let radio: Vec<_> = calls.iter().filter(|c| c.starts_with("radio")).collect();
    assert_eq!(radio, ["radio wifi off", "radio wifi on"].repeat(3).iter().collect::<Vec<_>>());
    let find = |p: &str| calls.iter().position(|c| c.contains(p)).unwrap();
    assert!(find("radio wifi on") < find("--rescan yes"));
}
