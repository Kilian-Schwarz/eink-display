//! Wann ein Rahmen von selbst aktualisiert: einmal je Nacht nachsehen, und erst
//! einspielen, wenn sich die Version anderswo bewährt haben kann.
//!
//! Sicherheitsupdates und abgelaufene Fristen warten gar nicht (`update.rs`).
//! Reine Rechnung, damit sie sich
//! ohne Uhr und Netz prüfen lässt. „Jetzt aktualisieren“ geht daran vorbei.

use eink_core::UpdateChannel as Channel;

const HOUR: i64 = 3600;
/// Der Rahmen muss mit der laufenden Version so lange gelebt haben. Sonst wäre
/// nach zwei schnellen Updates keine bewährte Version mehr zum Zurückfallen da.
pub const SETTLE: i64 = 24 * HOUR;
/// Kanal „stabil“: Wartezeit ab dem ersten Sehen …
pub const WAIT: i64 = 72 * HOUR;
/// … und so weit verteilen sich die Rahmen danach.
pub const SPREAD: i64 = 48 * HOUR;
/// Ohne eingestellte Ruhezeit: 2 bis 5 Uhr.
pub const NIGHT: (u16, u16) = (120, 300);

/// So lange nach seiner Minute darf der nächtliche Blick noch beginnen.
const WINDOW: u16 = 90;

/// Minute des Tages, zu der dieser Rahmen nachsieht: fest je Rahmen, verteilt
/// über die Ruhezeit, mit Abstand zu ihrem Anfang und Ende. `quiet` ist die
/// Ruhezeit in Minuten des Tages und darf über Mitternacht gehen.
pub fn slot(quiet: Option<(u16, u16)>, seed: u64) -> u16 {
    let length = |(from, to): (u16, u16)| (to + 1440 - from) % 1440;
    // Unter einer Stunde passt kein Update samt Probe hinein.
    let night = quiet.filter(|q| length(*q) >= 60).unwrap_or(NIGHT);
    let margin = 20;
    let room = u64::from(length(night) - 2 * margin);
    (night.0 + margin + (seed % room) as u16) % 1440
}

/// Zuletzt angebotene Version und wann sie dieser Rahmen zuerst sah. Liegt als
/// Zeile `<version> <sekunden>` in `/opt/eink/seen`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub version: String,
    pub first: i64,
}

impl Seen {
    /// Eine andere Version beginnt von vorn. War die Uhr beim ersten Sehen
    /// falsch und lag in der Zukunft, zählt ab jetzt.
    pub fn update(old: Option<Seen>, version: &str, now: i64) -> Seen {
        match old {
            Some(s) if s.version == version && s.first <= now => s,
            _ => Seen { version: version.into(), first: now },
        }
    }

    pub fn parse(line: &str) -> Option<Seen> {
        let (version, first) = line.trim().split_once(' ')?;
        Some(Seen { version: version.into(), first: first.parse().ok()? })
    }

    pub fn line(&self) -> String {
        format!("{} {}\n", self.version, self.first)
    }
}

/// Ab wann die Version eingespielt werden darf. `running_since`: seit wann die
/// laufende Version bestätigt ist (Änderungszeit von `/opt/eink/healthy`).
pub fn from(seen: &Seen, now: i64, channel: Channel, seed: u64, running_since: Option<i64>) -> i64 {
    let wait = match channel {
        Channel::Preview => 0,
        // Andere Bits als in `slot`, sonst hinge beides zusammen.
        Channel::Stable => WAIT + ((seed >> 32) % SPREAD as u64) as i64,
    };
    // Bestätigt „in der Zukunft“: Die Uhr war falsch, das hält nichts auf.
    let settled = running_since.filter(|s| *s <= now).map_or(0, |s| s + SETTLE);
    (seen.first + wait).max(settled)
}

/// Darf die Version jetzt eingespielt werden?
pub fn due(seen: &Seen, now: i64, channel: Channel, seed: u64, running_since: Option<i64>) -> bool {
    now >= from(seen, now, channel, seed, running_since)
}

/// Minuten bis zur nächsten Minute `slot`; 0, wenn sie gerade ist.
pub fn until(slot: u16, minute: u16) -> u16 {
    (slot + 1440 - minute) % 1440
}

/// Beginnt der nächtliche Blick jetzt? Mit Spielraum, weil die Uhr springen
/// oder der Rahmen zur genauen Minute aus sein kann.
pub fn tonight(slot: u16, minute: u16) -> bool {
    (minute + 1440 - slot) % 1440 < WINDOW
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_is_always_inside_the_night() {
        for seed in 0..5000u64 {
            let s = slot(Some((23 * 60, 6 * 60)), seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            assert!(!(5 * 60 + 40..23 * 60 + 20).contains(&s), "{s}");
            assert!((140..280).contains(&slot(None, seed)));
            assert!((140..280).contains(&slot(Some((600, 610)), seed)));
            let s = slot(Some((60, 120)), seed);
            assert!((80..100).contains(&s), "{s}");
        }
    }

    #[test]
    fn stable_waits_and_preview_does_not() {
        let seen = Seen::update(None, "2.1.0", 1000);
        assert!(due(&seen, 1000, Channel::Preview, 7, None));
        assert!(!due(&seen, 1000 + WAIT - 1, Channel::Stable, 0, None));
        for seed in [0, u64::MAX, 0xDEAD_BEEF_0000_0001] {
            assert!(due(&seen, 1000 + WAIT + SPREAD, Channel::Stable, seed, None));
        }
    }

    #[test]
    fn second_update_waits_for_the_first_to_settle() {
        let seen = Seen::update(None, "2.2.0", 0);
        let now = 30 * SETTLE;
        assert!(!due(&seen, now, Channel::Preview, 0, Some(now - SETTLE + 1)));
        assert!(due(&seen, now, Channel::Preview, 0, Some(now - SETTLE)));
        // Bestätigt „in der Zukunft“: Uhr war falsch, das hält nichts auf.
        assert!(due(&seen, now, Channel::Preview, 0, Some(now + 1)));
    }

    #[test]
    fn new_or_withdrawn_version_and_wrong_clock_restart_the_wait() {
        let a = Seen::update(None, "2.1.0", 5000);
        assert_eq!(Seen::update(Some(a.clone()), "2.1.0", 9000).first, 5000);
        assert_eq!(Seen::update(Some(a.clone()), "2.1.1", 9000).first, 9000);
        assert_eq!(Seen::update(Some(a.clone()), "2.1.0", 100).first, 100);
        assert_eq!(Seen::parse(&a.line()), Some(a));
        assert_eq!(Seen::parse("unsinn"), None);
    }

    #[test]
    fn the_window_survives_midnight_and_summer_time() {
        assert!(tonight(1430, 1430) && tonight(1430, 5) && !tonight(1430, 1429) && !tonight(1430, 81));
        // 2:30 gibt es in der Umstellungsnacht nicht, um 3:00 geht es weiter.
        assert!(tonight(150, 180));
        assert_eq!((until(150, 149), until(150, 150), until(150, 151)), (1, 0, 1439));
    }
}
