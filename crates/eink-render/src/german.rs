//! Deutsche Texte für Datum, Zahlen, Wetter und Home Assistant.

use jiff::civil::Date;

use crate::icon::Icon;

pub const WEEKDAYS: [&str; 7] =
    ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"];
pub const WEEKDAYS_SHORT: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
pub const MONTHS: [&str; 12] = [
    "Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober",
    "November", "Dezember",
];
/// Kurzformen nach Duden; Mai bis Juli und März bleiben.
pub const MONTHS_SHORT: [&str; 12] = [
    "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez.",
];

pub fn weekday(d: Date) -> &'static str {
    WEEKDAYS[d.weekday().to_monday_zero_offset() as usize]
}

pub fn weekday_short(d: Date) -> &'static str {
    WEEKDAYS_SHORT[d.weekday().to_monday_zero_offset() as usize]
}

pub fn month(d: Date) -> &'static str {
    MONTHS[d.month() as usize - 1]
}

pub fn month_short(d: Date) -> &'static str {
    MONTHS_SHORT[d.month() as usize - 1]
}

/// `Freitag, 25. Dezember 2026`
pub fn long_date(d: Date) -> String {
    format!("{}, {}.\u{a0}{} {}", weekday(d), d.day(), month(d), d.year())
}

/// `Freitag, 25. Dezember`
pub fn day_and_month(d: Date) -> String {
    format!("{}, {}.\u{a0}{}", weekday(d), d.day(), month(d))
}

/// `25.12.`
pub fn day_month(d: Date) -> String {
    format!("{:02}.{:02}.", d.day(), d.month())
}

/// `25.12.2026`
pub fn numeric(d: Date) -> String {
    format!("{:02}.{:02}.{}", d.day(), d.month(), d.year())
}

/// `Heute`, `Morgen`, `Mo 28.12.`, in einem anderen Jahr mit Jahreszahl.
pub fn near_day(d: Date, today: Date) -> String {
    match days_between(today, d) {
        0 => "Heute".into(),
        1 => "Morgen".into(),
        n if n > 330 => format!("{}\u{a0}{}", weekday_short(d), numeric(d)),
        _ => format!("{}\u{a0}{}", weekday_short(d), day_month(d)),
    }
}

pub fn days_between(a: Date, b: Date) -> i64 {
    a.until(b).map_or(0, |s| i64::from(s.get_days()))
}

pub fn days(n: i64) -> String {
    format!("{n}\u{a0}{}", if n == 1 { "Tag" } else { "Tage" })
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

/// Dezimalkomma, falls der Text eine Zahl ist.
pub fn localized(v: &str) -> String {
    match v.trim().parse::<f64>() {
        Ok(f) if f.is_finite() => v.trim().replace('.', ",").replacen('-', "\u{2212}", 1),
        _ => v.to_string(),
    }
}

/// Text und Symbol zum WMO-Code.
pub fn weather(code: u16) -> (&'static str, Icon) {
    match code {
        0 => ("Klarer Himmel", Icon::Sun),
        1 => ("Überwiegend klar", Icon::Partly),
        2 => ("Teilweise bewölkt", Icon::Partly),
        3 => ("Bedeckt", Icon::Overcast),
        45 => ("Nebel", Icon::Fog),
        48 => ("Reifnebel", Icon::Fog),
        51 => ("Leichter Nieselregen", Icon::Drizzle),
        53 => ("Nieselregen", Icon::Drizzle),
        55 => ("Starker Nieselregen", Icon::Drizzle),
        56 | 57 => ("Gefrierender Nieselregen", Icon::Drizzle),
        61 => ("Leichter Regen", Icon::Rain),
        63 => ("Mäßiger Regen", Icon::Rain),
        65 => ("Starker Regen", Icon::Rain),
        66 | 67 => ("Gefrierender Regen", Icon::Rain),
        71 => ("Leichter Schneefall", Icon::Snow),
        73 => ("Schneefall", Icon::Snow),
        75 => ("Starker Schneefall", Icon::Snow),
        77 => ("Schneegriesel", Icon::Snow),
        80 => ("Regenschauer", Icon::Rain),
        81 => ("Kräftige Schauer", Icon::Rain),
        82 => ("Heftige Schauer", Icon::Rain),
        85 | 86 => ("Schneeschauer", Icon::Snow),
        95 => ("Gewitter", Icon::Thunder),
        96 | 99 => ("Gewitter mit Hagel", Icon::Thunder),
        _ => ("Unbekannt", Icon::Cloud),
    }
}

pub fn alarm(state: &str) -> String {
    match state {
        "disarmed" => "Unscharf",
        "armed_home" => "Scharf (Anwesend)",
        "armed_away" => "Scharf (Abwesend)",
        "armed_night" => "Scharf (Nacht)",
        "armed_vacation" => "Scharf (Urlaub)",
        "armed_custom_bypass" => "Scharf (Benutzerdefiniert)",
        "arming" | "pending" => "Wird scharf…",
        "disarming" => "Wird unscharf…",
        "triggered" => "Ausgelöst",
        other => other,
    }
    .to_string()
}

pub fn presence(state: &str) -> String {
    match state {
        "home" => "Zuhause",
        "not_home" => "Abwesend",
        zone => zone,
    }
    .to_string()
}
