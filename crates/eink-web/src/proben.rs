//! Die Proben dieses Rahmens und die schon benutzten Aufgaben, siehe
//! `eink_tunnel::probe`. Nur im Speicher: Nach einem Neustart gilt keine alte
//! Unterschrift mehr. Zeiten sind `Clock::mono`.

use std::io;
use std::time::Duration;

use eink_tunnel::login::{hex, random};
use eink_tunnel::probe::NACHLAUF;

/// So alt darf die laufende Probe sein, wenn der Server das nächste Mal fragt.
const WECHSEL: Duration = Duration::from_secs(10 * 60);
const MAX_PROBEN: usize = 32;
const MAX_BENUTZT: usize = 64;

#[derive(Default)]
pub struct Proben {
    /// Probe und seit wann.
    laufend: Option<([u8; 32], Duration)>,
    /// Abgelöste und bis wann sie noch gelten, älteste zuerst.
    alt: Vec<([u8; 32], Duration)>,
    /// Aufgaben, die schon jemanden hereingelassen haben.
    benutzt: Vec<(Vec<u8>, Duration)>,
}

impl Proben {
    fn aufraeumen(&mut self, now: Duration) {
        self.alt.retain(|(_, bis)| *bis > now);
        self.benutzt.retain(|(_, bis)| *bis > now);
    }

    /// Für den Stand, in Hex. Eine zu alte wird dabei abgelöst.
    pub fn zeigen(&mut self, now: Duration) -> io::Result<String> {
        self.aufraeumen(now);
        if let Some((p, _)) = self.laufend.filter(|(_, seit)| now.saturating_sub(*seit) < WECHSEL) {
            return Ok(hex(&p));
        }
        let neu = random()?;
        self.abloesen(now);
        self.laufend = Some((neu, now));
        Ok(hex(&neu))
    }

    fn abloesen(&mut self, now: Duration) {
        if let Some((p, _)) = self.laufend.take() {
            self.alt.push((p, now + NACHLAUF));
        }
        // Platz für die nächste laufende.
        let zuviel = (self.alt.len() + 1).saturating_sub(MAX_PROBEN);
        self.alt.drain(..zuviel);
    }

    /// Alle, die jetzt gelten.
    pub fn gueltige(&mut self, now: Duration) -> impl Iterator<Item = &[u8; 32]> {
        self.aufraeumen(now);
        self.laufend.iter().chain(&self.alt).map(|(p, _)| p)
    }

    pub fn benutzt(&self, aufgabe: &[u8]) -> bool {
        self.benutzt.iter().any(|(a, _)| a == aufgabe)
    }

    /// Nach einer Anmeldung. Weil dabei auch die laufende Probe abgelöst wird,
    /// gilt nach `NACHLAUF` keine mehr, die in dieser Aufgabe stecken könnte.
    pub fn verbrauchen(&mut self, aufgabe: Vec<u8>, now: Duration) {
        self.aufraeumen(now);
        if self.benutzt.len() >= MAX_BENUTZT {
            // Lieber noch einmal bestätigen lassen als eine Wiederholung übersehen.
            return self.verwerfen();
        }
        self.abloesen(now);
        self.benutzt.push((aufgabe, now + NACHLAUF));
    }

    /// Ab jetzt gilt nichts mehr, was vorher unterschrieben wurde.
    pub fn verwerfen(&mut self) {
        *self = Proben::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;

    fn gelten(p: &mut Proben, now: Duration) -> Vec<String> {
        p.gueltige(now).map(|p| hex(p)).collect()
    }

    #[test]
    fn a_replaced_proof_stays_for_a_while_and_no_longer() {
        let mut p = Proben::default();
        let a = p.zeigen(S(0)).unwrap();
        assert_eq!(p.zeigen(S(599)).unwrap(), a);
        let b = p.zeigen(S(600)).unwrap();
        assert_ne!(a, b);
        assert_eq!(gelten(&mut p, S(600) + NACHLAUF - S(1)), [b.clone(), a]);
        assert_eq!(gelten(&mut p, S(600) + NACHLAUF), [b]);
        p.verwerfen();
        assert!(gelten(&mut p, S(601)).is_empty());
    }

    #[test]
    fn a_used_task_is_known_as_long_as_it_could_still_count() {
        let mut p = Proben::default();
        let a = p.zeigen(S(0)).unwrap();
        p.verbrauchen(vec![1], S(10));
        assert_ne!(p.zeigen(S(10)).unwrap(), a, "nach jeder Anmeldung eine neue");
        for t in 10..10 + NACHLAUF.as_secs() {
            assert_eq!(gelten(&mut p, S(t)).contains(&a), p.benutzt(&[1]), "{t}");
        }
        assert!(!gelten(&mut p, S(10) + NACHLAUF).contains(&a));
    }

    #[test]
    fn both_lists_are_limited() {
        let mut p = Proben::default();
        for n in 0..MAX_BENUTZT {
            p.zeigen(S(1)).unwrap();
            p.verbrauchen(vec![n as u8], S(1));
            assert!(gelten(&mut p, S(1)).len() < MAX_PROBEN);
        }
        p.zeigen(S(1)).unwrap();
        assert!(gelten(&mut p, S(1)).len() == MAX_PROBEN && p.benutzt(&[0]));
        p.verbrauchen(vec![200], S(1));
        assert!(gelten(&mut p, S(1)).is_empty(), "voll: alle Proben weg");
    }
}
