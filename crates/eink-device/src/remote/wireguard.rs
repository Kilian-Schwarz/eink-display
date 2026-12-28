//! WireGuard mit fertiger Datei, etwa von einer FRITZ!Box. NetworkManager kann
//! das von sich aus, es wird nichts installiert.
//!
//! Von der Datei bleibt nur, was eine Verbindung braucht. Befehle (`PostUp`),
//! Namensdienst und „alles durch den Tunnel“ fallen weg.

use std::net::IpAddr;

use eink_core::ports::PortError;
use eink_core::{say, RemoteProvider, RemoteRequest, RemoteState, RemoteStatus};

use super::{invalid, net::overlap, Fields, Helper, Interface, Provider};
use crate::HOTSPOT_IP;

pub struct Wireguard;

#[derive(Default)]
struct Peer {
    public: String,
    shared: String,
    endpoint: String,
    allowed: Vec<(IpAddr, u8)>,
    keepalive: Option<u16>,
    /// `0.0.0.0/0` stand darin.
    everything: bool,
}

/// 32 Byte in Base64.
fn key(s: &str) -> Option<String> {
    let body = s.strip_suffix('=')?;
    (body.len() == 43 && body.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/".contains(&b))).then(|| s.to_string())
}

fn nets(s: &str) -> Option<Vec<(IpAddr, u8)>> {
    s.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let (ip, len) = s.split_once('/').map_or((s, None), |(ip, len)| (ip, Some(len)));
            let ip: IpAddr = ip.trim().parse().ok()?;
            let max = if ip.is_ipv4() { 32 } else { 128 };
            let len = len.map_or(Some(max), |l| l.trim().parse().ok())?;
            (len <= max).then_some((ip, len))
        })
        .collect()
}

fn endpoint(s: &str) -> Option<String> {
    let (host, port) = s.rsplit_once(':')?;
    let host_ok = match host.strip_prefix('[') {
        Some(v6) => v6.strip_suffix(']')?.parse::<std::net::Ipv6Addr>().is_ok(),
        None => {
            !host.is_empty()
                && host.len() <= 253
                && !host.starts_with(['-', '.'])
                && host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        }
    };
    (host_ok && port.parse::<u16>().is_ok_and(|p| p > 0)).then(|| s.to_string())
}

fn list(nets: &[(IpAddr, u8)]) -> String {
    nets.iter().map(|(ip, len)| format!("{ip}/{len}")).collect::<Vec<_>>().join(", ")
}

/// Bereinigte Datei, oder was daran nicht geht.
fn sanitize(text: &str, lan: &[Interface]) -> Result<String, PortError> {
    let broken = || invalid(say!(de: "Das ist keine vollständige WireGuard-Datei. Sie enthält die Abschnitte [Interface] und [Peer] und endet meist auf .conf.", en: "That isn’t a complete WireGuard file. It contains the sections [Interface] and [Peer] and usually ends in .conf."));
    if text.len() > 8192 {
        return Err(broken());
    }
    let (mut private, mut address, mut mtu) = (None, Vec::new(), None);
    let mut peers: Vec<Peer> = Vec::new();
    let mut section = "";
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        match line.to_ascii_lowercase().as_str() {
            "[interface]" => {
                section = "interface";
                continue;
            }
            "[peer]" => {
                section = "peer";
                peers.push(Peer::default());
                continue;
            }
            _ => {}
        }
        let (name, value) = line.split_once('=').ok_or_else(broken)?;
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        match (section, name.as_str(), peers.last_mut()) {
            ("interface", "privatekey", _) => private = Some(key(value).ok_or_else(broken)?),
            ("interface", "address", _) => address.extend(nets(value).ok_or_else(broken)?),
            ("interface", "mtu", _) => {
                mtu = Some(value.parse::<u16>().ok().filter(|m| (1280..=1500).contains(m)).ok_or_else(broken)?);
            }
            ("peer", "publickey", Some(p)) => p.public = key(value).ok_or_else(broken)?,
            ("peer", "presharedkey", Some(p)) => p.shared = key(value).ok_or_else(broken)?,
            ("peer", "endpoint", Some(p)) => p.endpoint = endpoint(value).ok_or_else(broken)?,
            ("peer", "persistentkeepalive", Some(p)) => p.keepalive = value.parse().ok(),
            ("peer", "allowedips", Some(p)) => {
                for (ip, len) in nets(value).ok_or_else(broken)? {
                    // Auch 0.0.0.0/1 und 2000::/3 heißen „alles“.
                    if len < if ip.is_ipv4() { 8 } else { 7 } {
                        p.everything = true;
                    } else {
                        p.allowed.push((ip, len));
                    }
                }
            }
            // Befehle, Namensdienst, Tabellen, Port: bewusst nicht übernommen.
            _ => {}
        }
    }
    let private = private.ok_or_else(broken)?;
    if address.is_empty() || peers.is_empty() || peers.len() > 8 || peers.iter().any(|p| p.public.is_empty()) {
        return Err(broken());
    }
    if peers.iter().all(|p| p.endpoint.is_empty()) {
        return Err(invalid(say!(de: "In der Datei fehlt die Adresse der Gegenstelle (Endpoint). Ohne sie kann der Rahmen sich nicht verbinden.", en: "The file is missing the other side’s address (Endpoint). Without it the frame can’t connect.")));
    }
    for p in &mut peers {
        if p.allowed.is_empty() && p.everything {
            // Nur das VPN selbst, wenn die Datei verrät, wie groß es ist.
            p.allowed = address.iter().copied().filter(|(ip, len)| ip.is_ipv4() && *len < 32).collect();
        }
        if p.allowed.is_empty() {
            return Err(invalid(say!(de: "Die Datei leitet den ganzen Internetverkehr um. Trage beim Erstellen unter „AllowedIPs“ nur das Netz ein, aus dem du den Rahmen erreichen willst.", en: "The file redirects all internet traffic. When you create it, enter under “AllowedIPs” only the network you want to reach the frame from.")));
        }
    }
    let hotspot = (IpAddr::V4(HOTSPOT_IP), 24);
    let home = lan.iter().filter(|i| i.address.is_ipv4()).map(|i| (i.address, i.prefix)).chain([hotspot]);
    let used: Vec<_> = address.iter().chain(peers.iter().flat_map(|p| &p.allowed)).copied().collect();
    for (ip, len) in home {
        if used.iter().any(|(a, l)| overlap(*a, *l, ip, len)) {
            return Err(PortError::new(409, "clash", say!(de: "Das Netz in der Datei hat dieselben Adressen wie das WLAN des Rahmens (oft 192.168.178.x bei zwei FRITZ!Boxen). Damit wäre er zu Hause nicht mehr erreichbar. Ändere in einem der beiden Router den Adressbereich oder nimm NetBird.", en: "The network in the file uses the same addresses as the frame’s Wi-Fi (often 192.168.178.x with two FRITZ!Box routers). You could no longer reach the frame at home. Change the address range on one of the two routers, or use NetBird.")));
        }
    }
    let mut out = format!("[Interface]\nPrivateKey = {private}\nAddress = {}\n", list(&address));
    if let Some(mtu) = mtu {
        out += &format!("MTU = {mtu}\n");
    }
    for p in peers {
        out += &format!("[Peer]\nPublicKey = {}\n", p.public);
        if !p.shared.is_empty() {
            out += &format!("PresharedKey = {}\n", p.shared);
        }
        out += &format!("AllowedIPs = {}\n", list(&p.allowed));
        if !p.endpoint.is_empty() {
            // Ohne regelmäßiges Lebenszeichen schließt der Router den Weg zurück.
            let keepalive = p.keepalive.filter(|k| (10..=60).contains(k)).unwrap_or(25);
            out += &format!("Endpoint = {}\nPersistentKeepalive = {keepalive}\n", p.endpoint);
        }
    }
    Ok(out)
}

impl Provider for Wireguard {
    fn id(&self) -> RemoteProvider {
        RemoteProvider::Wireguard
    }

    fn request(&self, r: &RemoteRequest, lan: &[Interface]) -> Result<String, PortError> {
        if r.config.trim().is_empty() {
            return Ok(String::new());
        }
        Ok(sanitize(&r.config, lan)?.lines().map(|l| format!("wg={l}\n")).collect())
    }

    fn read(&self, _: &dyn Helper, status: &Fields, out: &mut RemoteStatus) {
        if status.get("wireguard_aktiv") != "activated" {
            return;
        }
        out.state = RemoteState::Connected;
        out.address = status.get("wireguard_adresse").split(['/', ',', ' ']).next().and_then(|ip| ip.parse().ok());
        out.answered = Some(status.get("wireguard_empfangen").parse::<u64>().is_ok_and(|n| n > 0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

    fn lan(ip: [u8; 4]) -> Vec<Interface> {
        vec![Interface { name: "wlan0".into(), address: ip.into(), prefix: 24, tunnel: false }]
    }

    fn file(address: &str, allowed: &str, extra: &str) -> String {
        format!("[Interface]\nPrivateKey = {K}\nAddress = {address}\n{extra}\n[Peer]\nPublicKey = {K}\nAllowedIPs = {allowed}\nEndpoint = vpn.example.org:51820\n")
    }

    #[test]
    fn keeps_only_what_a_connection_needs() {
        let extra = "DNS = 1.1.1.1\nPostUp = reboot\nTable = off\nListenPort = 1\n# Notiz";
        let out = sanitize(&file("10.8.0.2/24", "10.8.0.0/24, 0.0.0.0/0, ::/0", extra), &lan([192, 168, 1, 5])).unwrap();
        for gone in ["DNS", "PostUp", "reboot", "Table", "0.0.0.0", "::/0", "ListenPort"] {
            assert!(!out.contains(gone), "{gone}");
        }
        assert!(out.contains("AllowedIPs = 10.8.0.0/24\n") && out.contains("PersistentKeepalive = 25"));
    }

    #[test]
    fn everything_through_the_tunnel_shrinks_to_the_vpn() {
        let home = lan([192, 168, 1, 5]);
        let out = sanitize(&file("10.8.0.2/24", "0.0.0.0/1, 128.0.0.0/1", ""), &home).unwrap();
        assert!(out.contains("AllowedIPs = 10.8.0.2/24\n"), "{out}");
        assert_eq!(sanitize(&file("10.8.0.2/32", "0.0.0.0/0", ""), &home).unwrap_err().status, 400);
    }

    #[test]
    fn never_covers_the_home_network_or_the_hotspot() {
        let home = lan([192, 168, 178, 30]);
        for (address, allowed) in [
            ("192.168.178.201/24", "192.168.178.0/24"),
            ("10.8.0.2/32", "192.168.0.0/16"),
            ("10.8.0.2/32", "10.42.0.0/16"),
            ("10.8.0.2/32", "10.0.0.0/8"),
        ] {
            assert_eq!(sanitize(&file(address, allowed, ""), &home).unwrap_err().code, "clash", "{allowed}");
        }
        assert!(sanitize(&file("192.168.178.201/24", "192.168.178.0/24", ""), &lan([192, 168, 1, 5])).is_ok());
    }

    #[test]
    fn refuses_everything_else() {
        let home = lan([192, 168, 1, 5]);
        let good = file("10.8.0.2/24", "10.8.0.0/24", "");
        assert!(sanitize(&good, &home).is_ok());
        for bad in [
            String::new(),
            "hallo".into(),
            good.replace(K, "kurz="),
            good.replace("vpn.example.org:51820", "vpn.example.org:51820;id"),
            good.replace("vpn.example.org", "$(id)"),
            good.replace("vpn.example.org", "-x"),
            good.replace("10.8.0.0/24", "10.8.0.0/99"),
            good.replace("[Peer]", ""),
            good.replace("Endpoint", "Anders"),
            format!("{good}{}", "#".repeat(9000)),
        ] {
            assert_eq!(sanitize(&bad, &home).err().map(|e| e.status), Some(400), "{bad}");
        }
    }
}
