//! Design im Dateiformat v2, unverändert lesbar für die Go-Version, samt
//! Übernahme des alten Formats v1.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::serde_util::{null_default, number};

/// Freie Eigenschaften eines Elements bzw. unbekannte Felder einer Datei.
pub type Props = serde_json::Map<String, Value>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Design {
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// Immer 2.
    pub version: u32,
    #[serde(default)]
    pub canvas: Canvas,
    #[serde(default, deserialize_with = "null_default")]
    pub elements: Vec<Element>,
    #[serde(default)]
    pub timestamp: String,
    /// Standarddesign, wenn der Plan nichts anderes sagt.
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub keep_alive: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<jiff::Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<jiff::Timestamp>,
    /// Unbekannte Felder, auch `conditionalRules`.
    #[serde(flatten)]
    pub extra: Props,
}

impl Design {
    /// Leeres Design in Panelgröße.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Design {
            id: id.into(),
            name: name.into(),
            version: 2,
            canvas: Canvas::default(),
            elements: Vec::new(),
            timestamp: String::new(),
            active: false,
            keep_alive: false,
            created_at: None,
            updated_at: None,
            extra: Props::new(),
        }
    }

    /// Liest v2 oder übernimmt v1. `file_id` ist der Dateiname ohne Endung und
    /// wird zur ID, wenn die Datei keine enthält.
    pub fn from_json(bytes: &[u8], file_id: &str) -> Result<Self, serde_json::Error> {
        let raw: Value = serde_json::from_slice(bytes)?;
        let version = raw.get("version").and_then(Value::as_u64).unwrap_or(0);
        let mut design = if version >= 2 || raw.get("elements").is_some_and(Value::is_array) {
            let mut raw = raw;
            if let Some(map) = raw.as_object_mut() {
                map.entry("version").or_insert(json!(2));
                map.entry("name").or_insert(json!(""));
            }
            serde_json::from_value::<Design>(raw)?
        } else {
            v1::migrate(serde_json::from_value(raw)?)
        };
        if design.id.is_empty() {
            design.id = file_id.to_string();
        }
        Ok(design)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    #[serde(default = "white")]
    pub background: String,
    #[serde(flatten)]
    pub extra: Props,
}

fn white() -> String {
    "#FFFFFF".to_string()
}

impl Default for Canvas {
    fn default() -> Self {
        Canvas {
            width: 800,
            height: 480,
            background: white(),
            extra: Props::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Element {
    #[serde(default)]
    pub id: String,
    /// `text`, `image`, `shape`, `widget_*`; `i-text` und `textbox` = `text`.
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, serialize_with = "number")]
    pub x: f64,
    #[serde(default, serialize_with = "number")]
    pub y: f64,
    #[serde(default, serialize_with = "number")]
    pub width: f64,
    #[serde(default, serialize_with = "number")]
    pub height: f64,
    /// Grad, Drehpunkt links oben (wie Go).
    #[serde(default, serialize_with = "number")]
    pub rotation: f64,
    #[serde(default, rename = "zIndex")]
    pub z_index: i64,
    #[serde(default)]
    pub locked: bool,
    /// `None` = sichtbar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    #[serde(default, rename = "groupId")]
    pub group_id: Option<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub properties: Props,
    /// Unbekannte Felder, auch `conditions`.
    #[serde(flatten)]
    pub extra: Props,
}

impl Element {
    pub fn is_visible(&self) -> bool {
        self.visible.unwrap_or(true)
    }
}

/// Toleranter Zugriff wie `GetProp*` der Go-Version: Zahl oder Zahl als Text,
/// `bool` oder `"true"`.
pub trait PropsExt {
    fn str_or<'a>(&'a self, key: &str, default: &'a str) -> Cow<'a, str>;
    fn f64_or(&self, key: &str, default: f64) -> f64;
    fn i64_or(&self, key: &str, default: i64) -> i64;
    fn bool_or(&self, key: &str, default: bool) -> bool;
}

impl PropsExt for Props {
    fn str_or<'a>(&'a self, key: &str, default: &'a str) -> Cow<'a, str> {
        match self.get(key) {
            Some(Value::String(s)) => Cow::Borrowed(s),
            Some(Value::Number(n)) => match n.as_f64() {
                Some(f) if !n.is_i64() && !n.is_u64() => Cow::Owned(f.to_string()),
                _ => Cow::Owned(n.to_string()),
            },
            _ => Cow::Borrowed(default),
        }
    }

    fn f64_or(&self, key: &str, default: f64) -> f64 {
        match self.get(key) {
            Some(Value::Number(n)) => n.as_f64(),
            Some(Value::String(s)) => s.trim().parse().ok(),
            _ => None,
        }
        .filter(|f| f.is_finite())
        .unwrap_or(default)
    }

    fn i64_or(&self, key: &str, default: i64) -> i64 {
        match self.get(key) {
            Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
            Some(Value::String(s)) => s.trim().parse().ok(),
            _ => None,
        }
        .unwrap_or(default)
    }

    fn bool_or(&self, key: &str, default: bool) -> bool {
        match self.get(key) {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => s == "true",
            _ => default,
        }
    }
}

/// Altes Format mit `modules`, Beleg `migrateV1ToV2` in `services/design.go`.
mod v1 {
    use super::*;

    const OFFSET_X: f64 = 200.0;
    const OFFSET_Y: f64 = 160.0;

    #[derive(Deserialize)]
    pub struct Old {
        #[serde(default)]
        name: String,
        #[serde(default)]
        timestamp: String,
        #[serde(default)]
        active: bool,
        #[serde(default)]
        keep_alive: bool,
        #[serde(default, deserialize_with = "null_default")]
        resolution: Vec<u32>,
        #[serde(default, deserialize_with = "null_default")]
        modules: Vec<Module>,
    }

    #[derive(Deserialize)]
    struct Module {
        #[serde(default, rename = "type")]
        kind: String,
        #[serde(default)]
        content: String,
        #[serde(default)]
        position: Position,
        #[serde(default)]
        size: Size,
        #[serde(default, rename = "styleData", deserialize_with = "null_default")]
        style: Props,
    }

    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Position {
        x: f64,
        y: f64,
    }

    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Size {
        width: f64,
        height: f64,
    }

    pub fn migrate(old: Old) -> Design {
        let mut design = Design::new("", old.name);
        if let [w, h, ..] = old.resolution[..] {
            design.canvas.width = w;
            design.canvas.height = h;
        }
        design.timestamp = old.timestamp;
        design.active = old.active;
        design.keep_alive = old.keep_alive;
        design.elements = old
            .modules
            .into_iter()
            .enumerate()
            .map(|(i, m)| element(i, m))
            .collect();
        design
    }

    fn element(index: usize, m: Module) -> Element {
        let mut props = Props::new();
        copy(
            &m.style,
            &mut props,
            &[
                ("font", "fontFamily"),
                ("fontSize", "fontSize"),
                ("textAlign", "textAlign"),
                ("textColor", "color"),
                ("newsHeadline", "title"),
            ],
        );
        for (from, to) in [
            ("fontBold", "bold"),
            ("fontItalic", "italic"),
            ("fontStrike", "strikethrough"),
        ] {
            if m.style.bool_or(from, false) {
                props.insert(to.into(), json!(true));
            }
        }

        let kind = match m.kind.as_str() {
            "image" => "image",
            "weather" => "widget_weather",
            "datetime" => "widget_clock",
            "timer" => "widget_timer",
            "calendar" => "widget_calendar",
            "news" => "widget_news",
            "line" => "shape",
            _ => "text",
        };
        match m.kind.as_str() {
            "text" | "news" => {
                props.insert("content".into(), json!(m.content));
            }
            "image" => copy(
                &m.style,
                &mut props,
                &[
                    ("image", "src"),
                    ("crop_x", "cropX"),
                    ("crop_y", "cropY"),
                    ("crop_w", "cropW"),
                    ("crop_h", "cropH"),
                ],
            ),
            "datetime" => {
                props.insert("format".into(), json!("YYYY-MM-DD HH:mm"));
                copy(&m.style, &mut props, &[("datetimeFormat", "format")]);
            }
            "weather" => {
                props.insert("style".into(), json!("compact"));
                copy(
                    &m.style,
                    &mut props,
                    &[
                        ("latitude", "latitude"),
                        ("longitude", "longitude"),
                        ("locationName", "location"),
                        ("weatherStyle", "style"),
                    ],
                );
            }
            "timer" => copy(
                &m.style,
                &mut props,
                &[("timerTarget", "targetDate"), ("timerFormat", "format")],
            ),
            "calendar" => copy(
                &m.style,
                &mut props,
                &[("calendarURL", "icalUrl"), ("maxEvents", "maxEvents")],
            ),
            "line" => {
                props.insert("shape".into(), json!("rectangle"));
                props.insert("fill".into(), json!(true));
            }
            _ => {}
        }

        Element {
            id: format!("migrated_{index}"),
            kind: kind.into(),
            x: m.position.x - OFFSET_X,
            y: m.position.y - OFFSET_Y,
            width: m.size.width,
            height: m.size.height,
            rotation: 0.0,
            z_index: index as i64,
            locked: false,
            visible: Some(true),
            group_id: None,
            properties: props,
            extra: Props::new(),
        }
    }

    fn copy(from: &Props, to: &mut Props, keys: &[(&str, &str)]) {
        for (old, new) in keys {
            if let Some(v) = from.get(*old).filter(|v| !v.is_null()) {
                to.insert((*new).into(), v.clone());
            }
        }
    }
}

impl Design {
    /// Zeigt den Zugang zu einem WLAN. So eine Seite ist nur zu Hause zu sehen.
    pub fn has_wifi_code(&self) -> bool {
        self.elements.iter().any(|e| {
            let p = &e.properties;
            let content = p.get("content").and_then(|c| c.as_str()).unwrap_or_default().trim_start();
            p.contains_key("qrOf") || p.contains_key("wifi") || content.get(..5).is_some_and(|c| c.eq_ignore_ascii_case("wifi:"))
        })
    }
}
