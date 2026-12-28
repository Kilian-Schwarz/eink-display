//! Texte und Elemente nach Tageszeit und Anlass. Alles folgt aus den
//! Eigenschaften und dem Zeitpunkt: Zwei Rahmen zeigen denselben Satz.
//!
//! `variants`  `[{from, to, days?, texts}]`, Uhrzeiten `HH:MM`; `to <= from`
//!             läuft über Mitternacht, gleich heißt rund um die Uhr
//! `occasions` `[{on, texts}]`, `on` ist `MM-TT` oder `easter`
//! `useBirthdays` gratuliert nach der Liste des Rahmens (`people`)
//! `name`      für `{name}`
//! `text`      bleibt der Satz, wenn nichts passt
//! `shown`     `{from, to, days?}`: Element nur dann zeigen

use eink_core::{Lang, Props, PropsExt, Weekday};
use jiff::civil::{Date, Time};
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{Timestamp, ToSpan, Zoned};
use serde_json::Value;

use eink_core::people::{Person, PersonKind};

use crate::{words, holidays};

/// So viele Tage voraus wird nach dem nächsten anderen Satz gesucht.
const AHEAD: i64 = 8;
const MAX_SECTIONS: usize = 24;
/// Von so vielen langen Sätzen richtet sich die Schriftgröße.
const MAX_PEERS: usize = 6;
const EPOCH: Date = Date::constant(1970, 1, 1);

struct Span {
    from: Time,
    to: Time,
    /// Bit 0 = Montag; 0 = jeden Tag.
    days: u8,
}

impl Span {
    /// `None`, wenn eine Uhrzeit unlesbar ist: Der Abschnitt gilt dann nie.
    fn parse(p: &Props) -> Option<Span> {
        let days = p.get("days").and_then(Value::as_array).map_or(0, |list| {
            list.iter()
                .filter_map(|d| serde_json::from_value::<Weekday>(d.clone()).ok())
                .fold(0u8, |m, d| m | 1 << d as u8)
        });
        Some(Span { from: time(&p.str_or("from", ""))?, to: time(&p.str_or("to", ""))?, days })
    }

    fn on(&self, d: Date) -> bool {
        self.days == 0 || self.days & 1 << d.weekday().to_monday_zero_offset() != 0
    }

    /// Abschnitt, der an diesem Tag beginnt. Verglichen werden Zeitpunkte, damit
    /// er in der Nacht der Zeitumstellung weder doppelt kommt noch fehlt.
    fn at(&self, d: Date, tz: &TimeZone) -> Option<(Timestamp, Timestamp)> {
        if !self.on(d) {
            return None;
        }
        let end = if self.to > self.from { d } else { d.tomorrow().ok()? };
        let (from, to) = (instant(tz, d, self.from)?, instant(tz, end, self.to)?);
        (from < to).then_some((from, to))
    }

    /// Beginn und Tag des laufenden Abschnitts.
    fn running(&self, now: &Zoned) -> Option<(Timestamp, Date)> {
        let today = now.date();
        [Some(today), today.yesterday().ok()].into_iter().flatten().find_map(|d| {
            let (from, to) = self.at(d, now.time_zone())?;
            (from <= now.timestamp() && now.timestamp() < to).then_some((from, d))
        })
    }

    /// Wer schläft, will keinen Festtagsgruß, sondern eine gute Nacht.
    fn night(&self) -> bool {
        self.from != self.to && (self.from.hour() >= 20 || self.from.hour() < 4)
    }

    /// Laufende Nummer dieses Tages unter den Tagen, an denen der Abschnitt
    /// gilt. So wechselt auch ein Satz nur für sonntags jede Woche.
    fn count(&self, d: Date) -> i64 {
        // Der 01.01.1970 war ein Donnerstag; Wochen beginnen am Montag.
        let day = words::days_between(EPOCH, d) + 3;
        if self.days == 0 {
            return day;
        }
        let before = self.days & ((1u8 << day.rem_euclid(7)) - 1);
        day.div_euclid(7) * i64::from(self.days.count_ones()) + i64::from(before.count_ones())
    }
}

fn time(s: &str) -> Option<Time> {
    let (h, m) = s.trim().split_once(':')?;
    let part = |v: &str| (v.len() == 2).then(|| v.parse::<i8>().ok()).flatten();
    Time::new(part(h)?, part(m)?, 0, 0).ok()
}

/// Uhrzeit, die es wegen der Zeitumstellung nicht gibt: der Moment des
/// Vorstellens. Doppelte: die erste.
fn instant(tz: &TimeZone, d: Date, t: Time) -> Option<Timestamp> {
    let civil = d.to_datetime(t);
    let at = tz.to_ambiguous_timestamp(civil);
    match at.offset() {
        AmbiguousOffset::Gap { after, .. } => {
            let early = after.to_timestamp(civil).ok()?;
            tz.following(early).next().map(|t| t.timestamp())
        }
        _ => at.earlier().ok(),
    }
}

/// Erste Grenze nach `now`, an der `state` anders ausfällt. Bleibt alles gleich,
/// der letzte geprüfte Zeitpunkt: Dann wird neu gesucht, das Bild bleibt.
fn next<T: PartialEq>(
    spans: &[&Span],
    now: &Zoned,
    state: impl Fn(&Zoned) -> T,
) -> Option<Timestamp> {
    let mut edges: Vec<Timestamp> = (-1..=AHEAD)
        .filter_map(|n| now.date().checked_add(n.days()).ok())
        .flat_map(|d| spans.iter().filter_map(move |s| s.at(d, now.time_zone())))
        .flat_map(|(a, b)| [a, b])
        .filter(|t| *t > now.timestamp())
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let current = state(now);
    let differs = |t: &Timestamp| state(&t.to_zoned(now.time_zone().clone())) != current;
    edges.iter().copied().find(differs).or(edges.last().copied())
}

struct Section {
    span: Span,
    texts: Vec<String>,
}

pub struct Greeting {
    lang: Lang,
    sections: Vec<Section>,
    occasions: Vec<(String, Vec<String>)>,
    people: Vec<Person>,
    name: String,
    fallback: String,
}

fn entries<'a>(p: &'a Props, key: &str) -> impl Iterator<Item = &'a Props> {
    let list = p.get(key).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    list.iter().filter_map(Value::as_object).take(MAX_SECTIONS)
}

/// Leere Sätze zählen nicht mit, sonst bliebe das Feld an manchen Tagen leer.
fn texts(p: &Props) -> Vec<String> {
    let many = p.get("texts").and_then(Value::as_array).into_iter().flatten();
    many.chain(p.get("text"))
        .filter_map(Value::as_str)
        .map(str::trim_end)
        .filter(|t| !t.trim().is_empty())
        .map(Into::into)
        .collect()
}

impl Greeting {
    /// `None`: gewöhnlicher Text.
    pub fn parse(lang: Lang, p: &Props, fallback: String) -> Option<Greeting> {
        let sections: Vec<_> = entries(p, "variants")
            .filter_map(|v| Some(Section { span: Span::parse(v)?, texts: texts(v) }))
            .collect();
        if sections.is_empty() {
            return None;
        }
        let occasions = entries(p, "occasions")
            .map(|o| (o.str_or("on", "").trim().to_string(), texts(o)))
            .filter(|(_, t)| !t.is_empty())
            .collect();
        let name = p.str_or("name", "").split_whitespace().collect::<Vec<_>>().join(" ");
        let on = p.bool_or("useBirthdays", false);
        let people = if on { crate::widgets::people(p) } else { Vec::new() };
        Some(Greeting { lang, sections, occasions, people, name, fallback })
    }

    /// Satz ohne gestellte Uhr.
    pub fn timeless(&self) -> String {
        // Der Wochentag wäre geraten.
        self.fill(&self.fallback, "")
    }

    pub fn sentence(&self, now: &Zoned) -> String {
        // Abschnitte für bestimmte Tage gehen vor, dann gilt der jüngste.
        let running = self.sections.iter().filter_map(|s| Some((s, s.span.running(now)?)));
        let Some((section, (_, day))) = running.max_by_key(|(s, (at, _))| (s.span.days != 0, *at))
        else {
            return self.fill(&self.fallback, words::weekday(self.lang, now.date()));
        };
        let special = self
            .occasions
            .iter()
            .filter(|_| !section.span.night())
            .find(|(on, _)| falls_on(on, day))
            .map(|(_, t)| t);
        if let Some(text) = self.birthday(day).filter(|_| special.is_none() && !section.span.night()) {
            return text;
        }
        let list = special.unwrap_or(&section.texts);
        let text = match list.len() {
            0 => &self.fallback,
            n => &list[section.span.count(day).rem_euclid(n as i64) as usize],
        };
        self.fill(text, words::weekday(self.lang, day))
    }

    /// Wer heute feiert. Den eigenen Namen spricht der Gruß direkt an.
    fn birthday(&self, day: Date) -> Option<String> {
        let l = self.lang;
        let today = |k| self.people.iter().filter(move |x| x.kind == k && x.in_year(day.year()) == Some(day));
        let born: Vec<_> = today(PersonKind::Birthday).collect();
        if born.iter().any(|x| x.name.trim().to_lowercase() == self.name.to_lowercase()) {
            return Some(format!("{}, {}!", l.pick("Alles Gute zum Geburtstag", "Happy birthday"), self.name));
        }
        let names: Vec<_> = born.iter().map(|x| x.name.trim()).collect();
        match (&names[..], born.first().and_then(|x| x.years(day))) {
            ([], _) => today(PersonKind::Anniversary).next().map(|x| format!("{}: {}", l.pick("Heute", "Today"), x.name.trim())),
            ([one], Some(n)) => Some(l.pick(format!("{one} wird heute {n}"), format!("{one} turns {n} today"))),
            ([one], None) => Some(l.pick(format!("{one} hat heute Geburtstag"), format!("It’s {one}’s birthday today"))),
            (all, _) => {
                let all = words::and(l, all);
                Some(l.pick(format!("{all} haben heute Geburtstag"), format!("It’s {all}’s birthday today")))
            }
        }
    }

    pub fn next(&self, now: &Zoned) -> Option<Timestamp> {
        let spans: Vec<_> = self.sections.iter().map(|s| &s.span).collect();
        next(&spans, now, |t| self.sentence(t))
    }

    /// Die längsten Sätze aller Tageszeiten: Nach ihnen richtet sich die
    /// Schriftgröße, damit sie nicht mit jedem Gruß springt.
    pub fn longest(&self) -> Vec<String> {
        let all = self.sections.iter().flat_map(|s| &s.texts).chain([&self.fallback]);
        let mut all: Vec<_> = all.map(|t| self.fill(t, self.lang.pick("Donnerstag", "Wednesday"))).collect();
        all.sort_by_key(|t| std::cmp::Reverse(t.chars().count()));
        all.dedup();
        all.truncate(MAX_PEERS);
        all
    }

    fn fill(&self, text: &str, weekday: &str) -> String {
        let text = put(&put(text, "{name}", &self.name), "{wochentag}", weekday);
        put(&text, "{weekday}", weekday)
    }
}

/// Ohne Wert verschwindet mit dem Platzhalter auch das Komma davor oder danach.
fn put(text: &str, mark: &str, value: &str) -> String {
    let mut out = String::with_capacity(text.len() + value.len());
    let mut rest = text;
    while let Some(at) = rest.to_ascii_lowercase().find(mark) {
        out.push_str(&rest[..at]);
        rest = &rest[at + mark.len()..];
        if !value.is_empty() {
            out.push_str(value);
            continue;
        }
        let kept = out.trim_end_matches([' ', ',']).len();
        out.truncate(kept);
        if out.is_empty() || out.ends_with('\n') {
            rest = rest.trim_start_matches([' ', ',']);
            let mut chars = rest.chars();
            if let Some(c) = chars.next() {
                out.extend(c.to_uppercase());
                rest = chars.as_str();
            }
        }
    }
    out + rest
}

fn falls_on(on: &str, d: Date) -> bool {
    if on == "easter" {
        return holidays::easter_sunday(d.year()) == d;
    }
    let md = |s: &str| {
        let (m, d) = s.split_once('-')?;
        Some((m.parse::<i8>().ok()?, d.parse::<i8>().ok()?))
    };
    // Wer am 29.02. Geburtstag hat, feiert sonst am 28.
    match md(on) {
        Some((2, 29)) if !d.in_leap_year() => (d.month(), d.day()) == (2, 28),
        Some(day) => (d.month(), d.day()) == day,
        None => false,
    }
}

/// Zeigt das Element sich gerade, und wann ändert sich das? `None`: immer.
pub fn shown(p: &Props, now: &Zoned) -> Option<(bool, Option<Timestamp>)> {
    let span = Span::parse(p.get("shown")?.as_object()?)?;
    let on = |t: &Zoned| span.running(t).is_some();
    Some((on(now), next(&[&span], now, on)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn props(v: Value) -> Props {
        v.as_object().unwrap().clone()
    }

    fn day(extra: Value) -> Greeting {
        let mut p = props(json!({ "text": "Hallo", "variants": [
            { "from": "05:00", "to": "11:00", "texts": ["Guten Morgen, {name}!", "Moin"] },
            { "from": "11:00", "to": "14:00", "texts": ["Mahlzeit"] },
            { "from": "14:00", "to": "18:00", "texts": ["", "  "] },
            { "from": "18:00", "to": "22:00", "texts": ["Guten Abend"] },
            { "from": "22:00", "to": "05:00", "texts": ["Gute Nacht", "Schlaf gut", "Träum schön"] },
        ] }));
        p.extend(props(extra));
        Greeting::parse(Lang::De, &p, "Hallo".into()).unwrap()
    }

    fn at(s: &str) -> Zoned {
        format!("{s}[Europe/Berlin]").parse().unwrap()
    }

    fn local(g: &Greeting, s: &str) -> String {
        let z = at(s);
        g.next(&z).unwrap().to_zoned(z.time_zone().clone()).strftime("%d.%m. %H:%M").to_string()
    }

    #[test]
    fn sections_change_exactly_at_their_edges() {
        let g = day(json!({}));
        assert_eq!(g.sentence(&at("2027-05-14T10:59:59")), g.sentence(&at("2027-05-14T05:00")));
        assert_eq!(g.sentence(&at("2027-05-14T11:00")), "Mahlzeit");
        assert_eq!(g.sentence(&at("2027-05-14T21:59:59")), "Guten Abend");
        assert_eq!(local(&g, "2027-05-14T09:12"), "14.05. 11:00");
        assert_eq!(local(&g, "2027-05-14T11:00"), "14.05. 14:00");
        assert_eq!(local(&g, "2027-05-14T23:00"), "15.05. 05:00");
    }

    #[test]
    fn the_night_keeps_its_sentence_past_midnight() {
        let g = day(json!({}));
        let first = g.sentence(&at("2027-05-14T22:00"));
        assert_eq!(first, g.sentence(&at("2027-05-15T04:59")));
        assert_ne!(first, g.sentence(&at("2027-05-15T22:00")));
    }

    #[test]
    fn empty_sentences_fall_back() {
        let g = day(json!({}));
        assert_eq!(g.sentence(&at("2027-05-14T15:00")), "Hallo");
        let none = Greeting::parse(Lang::De, 
            &props(json!({ "variants": [{ "from": "05:00", "to": "11:00", "texts": [] }] })),
            String::new(),
        );
        assert_eq!(none.unwrap().sentence(&at("2027-05-14T06:00")), "");
        assert!(Greeting::parse(Lang::De, &props(json!({ "variants": [] })), "x".into()).is_none());
        assert!(Greeting::parse(Lang::De, &props(json!({ "variants": [{ "from": "5", "to": "" }] })), "x".into()).is_none());
        assert!(Greeting::parse(Lang::De, &props(json!({ "variants": "kaputt" })), "x".into()).is_none());
    }

    #[test]
    fn names_leave_no_stray_comma() {
        let g = day(json!({ "name": " Oma  Berta " }));
        let both = [at("2027-05-14T06:00"), at("2027-05-15T06:00")].map(|z| g.sentence(&z));
        assert!(both.contains(&"Guten Morgen, Oma Berta!".to_string()), "{both:?}");
        assert_eq!(put("Guten Morgen, {name}!", "{name}", ""), "Guten Morgen!");
        assert_eq!(put("{Name}, schlaf gut", "{name}", ""), "Schlaf gut");
        assert_eq!(put("Für {name} und {name}", "{name}", "Ö"), "Für Ö und Ö");
        assert_eq!(put("Ärger {name}", "{name}", ""), "Ärger");
    }

    #[test]
    fn clock_changes_neither_repeat_nor_lose_a_section() {
        let g = Greeting::parse(Lang::De, 
            &props(json!({ "variants": [
                { "from": "02:30", "to": "12:00", "texts": ["früh"] },
                { "from": "12:00", "to": "02:30", "texts": ["spät"] },
            ] })),
            String::new(),
        )
        .unwrap();
        // 28.03.2027: 02:00 wird 03:00, 02:30 gibt es nicht.
        assert_eq!(g.sentence(&at("2027-03-28T01:59")), "spät");
        assert_eq!(local(&g, "2027-03-28T01:00"), "28.03. 03:00");
        assert_eq!(g.sentence(&at("2027-03-28T03:00")), "früh");
        // 31.10.2027: 02:30 kommt zweimal, der Wechsel nur beim ersten Mal.
        let first: Zoned = "2027-10-31T02:30+02:00[Europe/Berlin]".parse().unwrap();
        let again: Zoned = "2027-10-31T02:10+01:00[Europe/Berlin]".parse().unwrap();
        assert_eq!(g.next(&at("2027-10-31T01:00")), Some(first.timestamp()));
        assert_eq!((g.sentence(&first), g.sentence(&again)), ("früh".into(), "früh".into()));
        assert_eq!(local(&g, "2027-10-31T04:00"), "31.10. 12:00");
    }

    #[test]
    fn every_day_another_sentence_even_once_a_week() {
        let g = Greeting::parse(Lang::De, 
            &props(json!({ "variants": [
                { "from": "06:00", "to": "06:00", "texts": ["a", "b", "c"] },
                { "from": "08:00", "to": "12:00", "days": ["su"], "texts": ["1", "2", "3", "4", "5", "6", "7"] },
            ] })),
            String::new(),
        )
        .unwrap();
        let mut z = at("2026-12-20T09:00");
        let (mut daily, mut weekly) = (vec![], vec![]);
        for _ in 0..70 {
            if z.weekday() == jiff::civil::Weekday::Sunday {
                weekly.push(g.sentence(&z));
            }
            daily.push(g.sentence(&(&z + 5.hours())));
            z = z.tomorrow().unwrap();
        }
        assert!(daily.windows(3).all(|w| w[0] != w[1] && w[1] != w[2] && w[0] != w[2]));
        assert!(weekly.windows(2).all(|w| w[0] != w[1]), "{weekly:?}");
        assert_eq!(weekly.iter().collect::<std::collections::BTreeSet<_>>().len(), 7);
        // Rund um die Uhr, der neue Satz kommt um sechs.
        assert_eq!(local(&g, "2027-05-14T09:00"), "15.05. 06:00");
    }

    #[test]
    fn occasions_replace_the_day_but_not_the_night() {
        let g = day(json!({ "occasions": [
            { "on": "12-24", "texts": ["Frohe Weihnachten, {name}"] },
            { "on": "easter", "texts": ["Frohe Ostern"] },
            { "on": "02-29", "texts": ["Alles Gute"] },
            { "on": "quatsch", "texts": ["nie"] },
        ] }));
        assert_eq!(g.sentence(&at("2026-12-24T09:00")), "Frohe Weihnachten");
        // Die Nacht gehört noch zum 23.
        assert!(!g.sentence(&at("2026-12-24T04:00")).contains("Weihnachten"));
        assert!(!g.sentence(&at("2026-12-24T23:00")).contains("Weihnachten"));
        // Den ganzen Tag derselbe Satz: erst abends wieder ein Wechsel.
        assert_eq!(local(&g, "2026-12-24T09:00"), "24.12. 22:00");
        assert_eq!(g.sentence(&at("2027-03-28T12:00")), "Frohe Ostern");
        assert_eq!(g.sentence(&at("2027-02-28T12:00")), "Alles Gute");
        assert_eq!(g.sentence(&at("2028-02-28T12:00")), "Mahlzeit");
    }

    #[test]
    fn people_of_the_list_are_greeted_by_day() {
        let list = json!([
            { "name": "Oma Erna", "day": "05-03", "year": 1947, "kind": "birthday" },
            { "name": "Mia", "day": "02-29", "kind": "birthday" },
            { "name": "Ben", "day": "02-28", "kind": "birthday" },
            { "name": "Hochzeitstag", "day": "06-01", "kind": "anniversary" },
        ]);
        let g = day(json!({ "useBirthdays": true, "people": list.clone() }));
        assert_eq!(g.sentence(&at("2027-05-03T12:00")), "Oma Erna wird heute 80");
        assert!(!g.sentence(&at("2027-05-03T23:00")).contains("Erna"));
        assert_eq!(g.sentence(&at("2027-02-28T12:00")), "Mia und Ben haben heute Geburtstag");
        assert_eq!(g.sentence(&at("2028-02-28T12:00")), "Ben hat heute Geburtstag");
        assert_eq!(g.sentence(&at("2027-06-01T12:00")), "Heute: Hochzeitstag");
        let own = day(json!({ "useBirthdays": true, "name": "Oma Erna", "people": list.clone() }));
        assert_eq!(own.sentence(&at("2027-05-03T12:00")), "Alles Gute zum Geburtstag, Oma Erna!");
        assert_eq!(day(json!({ "people": list })).sentence(&at("2027-05-03T12:00")), "Mahlzeit");
    }

    #[test]
    fn a_text_that_never_changes_is_looked_at_rarely() {
        let g = Greeting::parse(Lang::De, 
            &props(json!({ "variants": [
                { "from": "06:00", "to": "18:00", "texts": ["Hallo"] },
                { "from": "18:00", "to": "06:00", "texts": ["Hallo"] },
            ] })),
            String::new(),
        )
        .unwrap();
        let z = at("2027-05-14T09:00");
        assert!(g.next(&z).unwrap().duration_since(z.timestamp()).as_hours() > 24 * 7);
    }

    #[test]
    fn elements_can_have_hours() {
        let p = props(json!({ "shown": { "from": "22:00", "to": "06:00", "days": ["fr"] } }));
        // 14.05.2027 ist ein Freitag; seine Nacht reicht in den Samstag.
        assert!(shown(&p, &at("2027-05-15T05:59")).unwrap().0);
        assert!(!shown(&p, &at("2027-05-15T06:00")).unwrap().0);
        let (on, until) = shown(&p, &at("2027-05-14T12:00")).unwrap();
        assert!(!on);
        assert_eq!(until, Some(at("2027-05-14T22:00").timestamp()));
        assert!(shown(&props(json!({ "shown": { "from": "x", "to": "y" } })), &at("2027-05-14T12:00")).is_none());
    }
}
