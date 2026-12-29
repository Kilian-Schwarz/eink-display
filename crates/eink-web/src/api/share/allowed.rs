//! Was von einem Element in eine Datei oder eine eigene Vorlage darf.
//!
//! Eine Erlaubnisliste: Was hier nicht steht, fällt weg. Wer eine neue
//! Einstellung baut, trägt sie hier ein; sonst schlägt der Test
//! `every_known_setting_is_decided` fehl.

use eink_core::Props;
use serde_json::{Map, Value};

use super::words::{is_address, is_wifi, Words};

pub(super) enum Rule {
    /// Aussehen und Auswahl: Zahl, Schalter oder ein kurzes Stichwort.
    Look,
    /// Sichtbarer Text: ohne WLAN-Codes, von Adressen bleibt der öffentliche Name.
    Text,
    /// Dateiname eines Fotos oder einer Schrift.
    File,
    Object(Fields),
    List(&'static Rule),
    /// Beliebige kurze Schlüssel mit Text, etwa Zeichen und ihre Namen.
    Named,
    /// Privat; das Feld bleibt leer stehen.
    Blank,
    /// Privat oder nur ein Merkzettel des Editors.
    Never,
}

pub(super) type Fields = &'static [(&'static str, Rule)];

use Rule::{Blank, File, List, Look, Named, Never, Object, Text};

const STYLE: Fields = &[
    ("color", Look),
    ("fill", Look),
    ("fillColor", Look),
    ("stroke", Look),
    ("headerColor", Look),
    ("accentColor", Look),
    ("iconColors", Object(&[("sun", Look), ("rain", Look)])),
    ("opacity", Look),
];

const TIME_OF_DAY: Fields =
    &[("part", Look), ("from", Look), ("to", Look), ("days", List(&Look)), ("texts", List(&Text)), ("text", Text)];

/// Für jede Art: Farben, Zeitfenster und die Fragen beim Ausfüllen.
const ALL: Fields = &[
    ("color", Look),
    ("fill", Look),
    ("fillColor", Look),
    ("stroke", Look),
    ("strokeWidth", Look),
    ("headerColor", Look),
    ("accentColor", Look),
    ("iconColors", Object(&[("sun", Look), ("rain", Look)])),
    ("opacity", Look),
    ("onColor", Object(STYLE)),
    ("shown", Object(&[("from", Look), ("to", Look), ("days", List(&Look)), ("part", Look)])),
    ("slot", Look),
    // Hinweis in einer übernommenen Seite; gilt nur auf diesem Rahmen.
    ("todo", Never),
    ("fixed", Look),
    ("ask", Text),
    ("askHint", Text),
    ("askList", Look),
    ("askMax", Look),
    ("askRows", Look),
    ("askDay", Look),
    ("askPart", Look),
    ("askPick", Named),
];

/// Für alles mit Schrift.
const LETTERS: Fields = &[
    ("arrange", Look),
    ("fontFill", Look),
    ("fontSize", Look),
    ("minFontSize", Look),
    ("fontFamily", File),
    ("fontWeight", Look),
    ("fontStyle", Look),
    ("strikethrough", Look),
    // Aus der ersten Fassung der Seiten.
    ("bold", Look),
    ("italic", Look),
    ("textAlign", Look),
    ("verticalAlign", Look),
    ("fit", Look),
    ("dateFormat", Look),
    ("dateScale", Look),
    ("layout", Look),
    ("style", Look),
    ("customTemplate", Text),
    ("whenEmpty", Look),
    ("emptyText", Text),
    ("maxAgeHours", Look),
    ("tickMinutes", Look),
    ("colorTickMinutes", Look),
    ("whenQuiet", Look),
    ("timezone", Look),
];

/// Der Ort entfällt; die Seite folgt dann dem Ort des anderen Rahmens.
const PLACE: Fields = &[("latitude", Never), ("longitude", Never), ("locationName", Never), ("usePlace", Look)];

/// Die Regeln einer Art. `None`: unbekannt, das Element bleibt draußen.
pub(super) fn rules(kind: &str) -> Option<[Fields; 4]> {
    const NONE: Fields = &[];
    Some(match kind {
        "text" => [ALL, LETTERS, NONE, &[
            ("text", Text),
            ("content", Text),
            ("name", Never),
            ("useBirthdays", Look),
            ("people", Never),
            ("variants", List(&Object(TIME_OF_DAY))),
            // Geburtstage nimmt `strip_private` vorher heraus.
            ("occasions", List(&Object(&[("on", Look), ("texts", List(&Text)), ("text", Text)]))),
        ]],
        "image" => [ALL, NONE, NONE, &[
            ("image", File),
            ("src", File),
            ("source", Object(&[("kind", Look), ("album", File), ("everyMinutes", Look), ("order", Look)])),
            ("resizeMode", Look),
            ("imageKind", Look),
            ("cropX", Look),
            ("cropY", Look),
            ("cropW", Look),
            ("cropH", Look),
            ("adjust", Object(&[("auto", Look), ("brightness", Look), ("contrast", Look), ("sharpness", Look), ("lift", Look)])),
            // Merkzettel für den Wechsel zwischen Foto und Diashow.
            ("slides", Never),
            ("single", Never),
        ]],
        // `qrOf` ist ein aus Rechtecken gebauter WLAN-Code: Das Element fällt ganz weg.
        "shape" => [ALL, NONE, NONE, &[("rx", Look), ("ry", Look), ("qrOf", Never)]],
        "widget_clock" => [ALL, LETTERS, NONE, &[("format", Text)]],
        "widget_calendar" => [ALL, LETTERS, NONE, &[
            ("icalUrl", Blank),
            // Name und Kürzel nennen Personen oder Vereine.
            ("calendars", List(&Object(&[("icalUrl", Blank), ("name", Never), ("mark", Never)]))),
            ("title", Text),
            ("maxEvents", Look),
            ("daysAhead", Look),
            ("showTime", Look),
        ]],
        "widget_timer" => [ALL, LETTERS, NONE, &[
            ("label", Text),
            ("format", Text),
            ("targetDate", Look),
            ("target", Object(&[
                ("kind", Look),
                ("date", Look),
                ("unit", Look),
                ("items", List(&Object(&[("title", Text), ("date", Look), ("yearly", Look)]))),
                ("icalUrl", Blank),
                ("match", Never),
            ])),
            ("afterEnd", Look),
            ("finishedText", Text),
            ("milestones", Look),
            ("milestoneText", Text),
        ]],
        "widget_holidays" => [ALL, LETTERS, NONE, &[("state", Look), ("count", Look)]],
        // Die Namen stehen nicht im Element, der Rahmen setzt sie erst beim Zeichnen ein.
        "widget_birthdays" => [ALL, LETTERS, NONE, &[("count", Look), ("daysAhead", Look), ("showAge", Look), ("people", Never)]],
        // Abholtage und Titel verraten Ort und Straße.
        "widget_pickups" => [ALL, LETTERS, NONE, &[
            ("icalUrl", Blank),
            ("pickups", Never),
            ("fromHour", Look),
            ("untilHour", Look),
            ("count", Look),
        ]],
        "widget_progress" => [ALL, LETTERS, NONE, &[("period", Look), ("barWidth", Look)]],
        "widget_weather" => [ALL, LETTERS, PLACE, NONE],
        "widget_forecast" => [ALL, LETTERS, PLACE, &[("days", Look)]],
        "widget_umbrella" => [ALL, LETTERS, PLACE, &[("fromHour", Look), ("toHour", Look)]],
        "widget_news" => [ALL, LETTERS, NONE, &[
            ("feedUrl", Blank),
            ("title", Text),
            ("maxItems", Look),
            ("showDescription", Look),
        ]],
        // Beschriftungen sind hier Namen von Räumen, Geräten und Personen.
        "widget_hass" => [ALL, LETTERS, NONE, &[("hassMode", Look), ("entityId", Blank), ("label", Blank)]],
        // Der Pfad gehört zur Adresse.
        "widget_custom" => [ALL, LETTERS, NONE, &[("url", Blank), ("jsonPath", Blank), ("prefix", Text), ("suffix", Text)]],
        "widget_system" => [ALL, LETTERS, NONE, &[("showLabels", Look)]],
        // Der fertige Code kann alles enthalten: WLAN, Visitenkarte, Adresse mit Token.
        "widget_qr" => [ALL, NONE, NONE, &[("wifi", Never), ("content", Never)]],
        _ => return None,
    })
}

fn find(rules: &[Fields], key: &str) -> Option<&'static Rule> {
    rules.iter().rev().find_map(|f| f.iter().find(|(k, _)| *k == key)).map(|(_, r)| r)
}

/// Lässt nur Erlaubtes stehen.
pub(super) fn keep(props: Props, rules: &[Fields], words: &Words) -> Props {
    props
        .into_iter()
        .filter_map(|(k, v)| {
            let v = pass(v, find(rules, &k)?, words)?;
            Some((k, v))
        })
        .collect()
}

fn pass(v: Value, rule: &Rule, words: &Words) -> Option<Value> {
    let quiet = |s: &str| !is_address(s) && !is_wifi(s) && !words.reveals(s);
    match (rule, v) {
        (Never, _) => None,
        (Blank, _) => Some(Value::String(String::new())),
        (Object(fields), Value::Object(map)) => Some(Value::Object(keep(map, &[*fields], words))),
        (List(rule), Value::Array(list)) => {
            Some(Value::Array(list.into_iter().filter_map(|v| pass(v, rule, words)).collect()))
        }
        (Named, Value::Object(map)) => Some(Value::Object(
            map.into_iter()
                .filter(|(k, _)| k.chars().count() <= 12 && quiet(k))
                .filter_map(|(k, v)| Some((k, pass(v, &Text, words)?)))
                .collect::<Map<_, _>>(),
        )),
        (Text, Value::String(s)) => Some(Value::String(words.clean(&s))),
        (Look | Text, v @ (Value::Number(_) | Value::Bool(_) | Value::Null)) => Some(v),
        (Look, Value::String(s)) => (s.chars().count() <= 40 && quiet(&s)).then_some(Value::String(s)),
        (File, Value::String(s)) => {
            (s.chars().count() <= 200 && !s.contains(['/', '\\']) && quiet(&s)).then_some(Value::String(s))
        }
        _ => None,
    }
}
