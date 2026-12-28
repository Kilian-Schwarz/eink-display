//! What the display writes by itself in both languages: dates, numbers,
//! weather and Home Assistant.

use eink_core::Lang;
use jiff::civil::Date;

use crate::icon::Icon;

type Names<const N: usize> = [&'static str; N];

const WEEKDAYS: [Names<7>; 2] = [
    ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"],
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"],
];
const WEEKDAYS_SHORT: [Names<7>; 2] = [
    ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"],
    ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
];
const MONTHS: [Names<12>; 2] = [
    [
        "Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober",
        "November", "Dezember",
    ],
    [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
        "November", "December",
    ],
];
/// German after Duden: May to July and March stay whole.
const MONTHS_SHORT: [Names<12>; 2] = [
    ["Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez."],
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
];

pub fn weekdays(l: Lang) -> &'static Names<7> {
    &WEEKDAYS[l as usize]
}

pub fn weekdays_short(l: Lang) -> &'static Names<7> {
    &WEEKDAYS_SHORT[l as usize]
}

pub fn months(l: Lang) -> &'static Names<12> {
    &MONTHS[l as usize]
}

pub fn months_short(l: Lang) -> &'static Names<12> {
    &MONTHS_SHORT[l as usize]
}

pub fn weekday(l: Lang, d: Date) -> &'static str {
    weekdays(l)[d.weekday().to_monday_zero_offset() as usize]
}

pub fn weekday_short(l: Lang, d: Date) -> &'static str {
    weekdays_short(l)[d.weekday().to_monday_zero_offset() as usize]
}

pub fn month(l: Lang, d: Date) -> &'static str {
    months(l)[d.month() as usize - 1]
}

pub fn month_short(l: Lang, d: Date) -> &'static str {
    months_short(l)[d.month() as usize - 1]
}

/// `Freitag, 25. Dezember 2026`, `Friday, 25 December 2026`
pub fn long_date(l: Lang, d: Date) -> String {
    format!("{} {}", day_and_month(l, d), d.year())
}

/// `Freitag, 25. Dezember`, `Friday, 25 December`
pub fn day_and_month(l: Lang, d: Date) -> String {
    format!("{}, {}{}\u{a0}{}", weekday(l, d), d.day(), l.pick(".", ""), month(l, d))
}

/// `25.12.`, `25 Dec`. Never 12/25: half of the readers would swap it.
pub fn day_month(l: Lang, d: Date) -> String {
    match l {
        Lang::De => format!("{:02}.{:02}.", d.day(), d.month()),
        Lang::En => format!("{}\u{a0}{}", d.day(), month_short(l, d)),
    }
}

/// `25.12.2026`, `25 Dec 2026`
pub fn numeric(l: Lang, d: Date) -> String {
    match l {
        Lang::De => format!("{:02}.{:02}.{}", d.day(), d.month(), d.year()),
        Lang::En => format!("{}\u{a0}{}", day_month(l, d), d.year()),
    }
}

/// `Fr, 25.12.2026`, `Fri 25 Dec 2026` from a finished date.
pub fn with_weekday(l: Lang, weekday: &str, date: &str) -> String {
    format!("{weekday}{}\u{a0}{date}", l.pick(",", ""))
}

/// `Heute`, `Morgen`, `Mo 28.12.`, in einem anderen Jahr mit Jahreszahl.
pub fn near_day(l: Lang, d: Date, today: Date) -> String {
    match days_between(today, d) {
        0 => l.pick("Heute", "Today").into(),
        1 => l.pick("Morgen", "Tomorrow").into(),
        n if n > 330 => format!("{}\u{a0}{}", weekday_short(l, d), numeric(l, d)),
        _ => format!("{}\u{a0}{}", weekday_short(l, d), day_month(l, d)),
    }
}

pub fn days_between(a: Date, b: Date) -> i64 {
    a.until(b).map_or(0, |s| i64::from(s.get_days()))
}

pub fn days(l: Lang, n: i64) -> String {
    format!("{n}\u{a0}{}", if n == 1 { l.pick("Tag", "day") } else { l.pick("Tage", "days") })
}

/// Gerundet, mit echtem Minuszeichen und ohne `-0`.
pub fn whole(v: f64) -> String {
    let n = v.round() as i64;
    if n < 0 {
        format!("\u{2212}{}", -n)
    } else {
        n.to_string()
    }
}

/// Deutsch mit Dezimalkomma, falls der Text eine Zahl ist.
pub fn localized(l: Lang, v: &str) -> String {
    match v.trim().parse::<f64>() {
        Ok(f) if f.is_finite() => v.trim().replace('.', l.pick(",", ".")).replacen('-', "\u{2212}", 1),
        _ => v.to_string(),
    }
}

/// Text und Symbol zum WMO-Code.
pub fn weather(l: Lang, code: u16) -> (&'static str, Icon) {
    let (de, en, icon) = match code {
        0 => ("Klarer Himmel", "Clear sky", Icon::Sun),
        1 => ("Überwiegend klar", "Mostly clear", Icon::Partly),
        2 => ("Teilweise bewölkt", "Partly cloudy", Icon::Partly),
        3 => ("Bedeckt", "Overcast", Icon::Overcast),
        45 => ("Nebel", "Fog", Icon::Fog),
        48 => ("Reifnebel", "Freezing fog", Icon::Fog),
        51 => ("Leichter Nieselregen", "Light drizzle", Icon::Drizzle),
        53 => ("Nieselregen", "Drizzle", Icon::Drizzle),
        55 => ("Starker Nieselregen", "Heavy drizzle", Icon::Drizzle),
        56 | 57 => ("Gefrierender Nieselregen", "Freezing drizzle", Icon::Drizzle),
        61 => ("Leichter Regen", "Light rain", Icon::Rain),
        63 => ("Mäßiger Regen", "Moderate rain", Icon::Rain),
        65 => ("Starker Regen", "Heavy rain", Icon::Rain),
        66 | 67 => ("Gefrierender Regen", "Freezing rain", Icon::Rain),
        71 => ("Leichter Schneefall", "Light snow", Icon::Snow),
        73 => ("Schneefall", "Snow", Icon::Snow),
        75 => ("Starker Schneefall", "Heavy snow", Icon::Snow),
        77 => ("Schneegriesel", "Snow grains", Icon::Snow),
        80 => ("Regenschauer", "Rain showers", Icon::Rain),
        81 => ("Kräftige Schauer", "Heavy showers", Icon::Rain),
        82 => ("Heftige Schauer", "Violent showers", Icon::Rain),
        85 | 86 => ("Schneeschauer", "Snow showers", Icon::Snow),
        95 => ("Gewitter", "Thunderstorm", Icon::Thunder),
        96 | 99 => ("Gewitter mit Hagel", "Thunderstorm with hail", Icon::Thunder),
        _ => ("Unbekannt", "Unknown", Icon::Cloud),
    };
    (l.pick(de, en), icon)
}

/// The longest of [`weather`].
pub fn longest_weather(l: Lang) -> &'static str {
    l.pick("Gefrierender Nieselregen", "Thunderstorm with hail")
}

pub fn alarm(l: Lang, state: &str) -> String {
    match state {
        "disarmed" => l.pick("Unscharf", "Disarmed"),
        "armed_home" => l.pick("Scharf (Anwesend)", "Armed (home)"),
        "armed_away" => l.pick("Scharf (Abwesend)", "Armed (away)"),
        "armed_night" => l.pick("Scharf (Nacht)", "Armed (night)"),
        "armed_vacation" => l.pick("Scharf (Urlaub)", "Armed (vacation)"),
        "armed_custom_bypass" => l.pick("Scharf (Benutzerdefiniert)", "Armed (custom)"),
        "arming" | "pending" => l.pick("Wird scharf…", "Arming…"),
        "disarming" => l.pick("Wird unscharf…", "Disarming…"),
        "triggered" => l.pick("Ausgelöst", "Triggered"),
        other => other,
    }
    .to_string()
}

pub fn presence(l: Lang, state: &str) -> String {
    match state {
        "home" => l.pick("Zuhause", "Home"),
        "not_home" => l.pick("Abwesend", "Away"),
        zone => zone,
    }
    .to_string()
}

/// `Restmüll, Bio und Papier`
pub fn and(l: Lang, names: &[&str]) -> String {
    match names {
        [rest @ .., last] if !rest.is_empty() => format!("{} {} {last}", rest.join(", "), l.pick("und", "and")),
        one => one.concat(),
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn dates_in_both_languages() {
        let d = date(2026, 12, 5);
        let plain = |s: String| s.replace('\u{a0}', " ");
        let all = |l| {
            [long_date(l, d), day_and_month(l, d), day_month(l, d), numeric(l, d), near_day(l, d, date(2026, 12, 1)),
                near_day(l, d, d), days(l, 1), with_weekday(l, weekday_short(l, d), &day_month(l, d))].map(plain)
        };
        assert_eq!(all(Lang::De), ["Samstag, 5. Dezember 2026", "Samstag, 5. Dezember", "05.12.", "05.12.2026",
            "Sa 05.12.", "Heute", "1 Tag", "Sa, 05.12."]);
        assert_eq!(all(Lang::En), ["Saturday, 5 December 2026", "Saturday, 5 December", "5 Dec", "5 Dec 2026",
            "Sat 5 Dec", "Today", "1 day", "Sat 5 Dec"]);
        assert_eq!((and(Lang::De, &["a"]), and(Lang::En, &["a", "b", "c"])), ("a".into(), "a, b and c".into()));
        assert_eq!((localized(Lang::De, "-3.2"), localized(Lang::En, "-3.2")), ("\u{2212}3,2".into(), "\u{2212}3.2".into()));
    }

    #[test]
    fn the_longest_weather_is_the_longest() {
        for l in [Lang::De, Lang::En] {
            let most = (0..100).map(|c| weather(l, c).0.chars().count()).max().unwrap();
            assert_eq!(longest_weather(l).chars().count(), most);
        }
    }
}
