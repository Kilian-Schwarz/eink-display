//! Rahmen im WLAN finden: eine Anfrage nach `_eink-frame._tcp.local` und das
//! Lesen der Antworten. Das Senden übernimmt, wer die Steckdose hat.

pub const GROUP: ([u8; 4], u16) = ([224, 0, 0, 251], 5353);
const SERVICE: [&str; 3] = ["_eink-frame", "_tcp", "local"];
const PTR: u16 = 12;
const SRV: u16 = 33;
/// Mehr Einträge schickt kein Avahi.
const MAX_RECORDS: usize = 64;

/// Anfrage nach allen Rahmen. Von einem beliebigen Port gesendet, kommen die
/// Antworten direkt zurück (RFC 6762, 6.7).
pub fn query() -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for part in SERVICE {
        q.push(part.len() as u8);
        q.extend_from_slice(part.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&PTR.to_be_bytes());
    q.extend_from_slice(&1u16.to_be_bytes());
    q
}

/// Ports der Rahmen, die in dieser Antwort stehen. Die Adresse ist der
/// Absender des Pakets. Ohne SRV-Eintrag gilt Port 80.
pub fn ports(packet: &[u8]) -> Vec<u16> {
    parse(packet).unwrap_or_default()
}

fn parse(p: &[u8]) -> Option<Vec<u16>> {
    let word = |i: usize| Some(u16::from_be_bytes([*p.get(i)?, *p.get(i + 1)?]));
    if word(2)? & 0x8000 == 0 {
        return None;
    }
    let mut at = 12;
    for _ in 0..word(4)?.min(8) {
        at = name(p, at)?.1 + 4;
    }
    let records = usize::from(word(6)?) + usize::from(word(8)?) + usize::from(word(10)?);
    let (mut found, mut pointed) = (Vec::new(), false);
    for _ in 0..records.min(MAX_RECORDS) {
        // Ein abgeschnittenes Paket: nehmen, was bis dahin stand.
        let Some((owner, after)) = name(p, at) else { break };
        let (Some(kind), Some(len)) = (word(after), word(after + 8)) else { break };
        let data = after + 10;
        if ours(&owner) {
            match kind {
                PTR => pointed = true,
                SRV if len >= 6 => {
                    if let Some(port) = word(data + 4).filter(|p| *p != 0) {
                        if !found.contains(&port) {
                            found.push(port);
                        }
                    }
                }
                _ => {}
            }
        }
        at = data + usize::from(len);
    }
    if found.is_empty() && pointed {
        found.push(80);
    }
    Some(found)
}

fn ours(labels: &[&[u8]]) -> bool {
    labels.len() >= 3
        && labels[labels.len() - 3..]
            .iter()
            .zip(SERVICE)
            .all(|(l, s)| l.eq_ignore_ascii_case(s.as_bytes()))
}

/// Name und Stelle dahinter. Verweise dürfen nur nach vorn zeigen, also endet
/// das Lesen immer.
fn name(p: &[u8], start: usize) -> Option<(Vec<&[u8]>, usize)> {
    let (mut at, mut end, mut limit) = (start, None, p.len());
    let mut labels = Vec::new();
    loop {
        let n = usize::from(*p.get(at)?);
        match n {
            0 => return Some((labels, end.unwrap_or(at + 1))),
            1..=63 => {
                labels.push(p.get(at + 1..at + 1 + n)?);
                if labels.len() > 32 {
                    return None;
                }
                at += 1 + n;
            }
            192.. => {
                let to = (n & 0x3f) << 8 | usize::from(*p.get(at + 1)?);
                end.get_or_insert(at + 2);
                if to >= at.min(limit) {
                    return None;
                }
                limit = to;
                at = to;
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(port: Option<u16>) -> Vec<u8> {
        let mut p = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 1];
        let service = p.len();
        p.extend_from_slice(&query()[12..query().len() - 4]);
        p.extend_from_slice(&[0, 12, 0, 1, 0, 0, 0, 10, 0, 7, 4]);
        let instance = p.len() - 1;
        p.extend_from_slice(b"Flur");
        p.extend_from_slice(&[0xc0, service as u8]);
        match port {
            Some(port) => {
                p.extend_from_slice(&[0xc0, instance as u8, 0, 33, 0x80, 1, 0, 0, 0, 10, 0, 7, 0, 0, 0, 0]);
                p.extend_from_slice(&port.to_be_bytes());
                p.push(0);
            }
            None => p[11] = 0,
        }
        p
    }

    #[test]
    fn finds_port_of_frames_only() {
        assert_eq!(ports(&answer(Some(8080))), [8080]);
        assert_eq!(ports(&answer(None)), [80]);
        let printer = String::from_utf8_lossy(&answer(Some(631))).replace("_eink-frame", "_ipp-frames");
        assert!(ports(printer.as_bytes()).is_empty());
        assert!(ports(&query()).is_empty(), "eigene Anfrage ist keine Antwort");
    }

    /// 10.000 Zufallspakete und 10.000 beschädigte echte Antworten.
    #[test]
    fn survives_garbage() {
        let mut seed = 7u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let good = answer(Some(80));
        for i in 0..20_000 {
            let mut p: Vec<u8> = if i % 2 == 0 {
                (0..next() % 400).map(|_| next() as u8).collect()
            } else {
                let mut g = good.clone();
                for _ in 0..1 + next() % 4 {
                    let at = next() as usize % g.len();
                    g[at] = next() as u8;
                }
                g.truncate(next() as usize % (good.len() + 1));
                g
            };
            if p.len() > 3 {
                p[2] |= 0x80;
            }
            assert!(ports(&p).len() <= MAX_RECORDS);
        }
    }
}
