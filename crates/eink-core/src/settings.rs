//! `settings.json` und `hass.json` im Format der Go-Version, dazu `eink.json`.

use serde::{Deserialize, Serialize};

use crate::design::Props;
use crate::energy::EnergyPrefs;
use crate::frame::PanelMode;
use crate::record::PanelType;
use crate::text::Lang;

pub const DISPLAY_7IN5_V2: &str = "waveshare_7in5_v2";
pub const DISPLAY_7IN3_E: &str = "waveshare_7in3_e";
pub const DEFAULT_REFRESH_INTERVAL: i64 = 3600;

/// Feldnamen und Weglassen leerer Werte wie `models.Settings` in Go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub display_type: String,
    /// Sekunden.
    #[serde(default)]
    pub refresh_interval: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub refresh_cron: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub render_quality: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dither_algorithm: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub calibration: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub panel_image_mode: String,
    /// `HH:MM`; beide leer = keine Ruhezeit.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sleep_start: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sleep_end: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup_completed: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_refresh_trigger: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_client_refresh: String,
    /// `de` or `en` for the display. Empty: nobody chose, see [`Settings::lang`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    #[serde(flatten)]
    pub extra: Props,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            display_type: DISPLAY_7IN3_E.into(),
            refresh_interval: DEFAULT_REFRESH_INTERVAL,
            refresh_cron: String::new(),
            render_quality: "high".into(),
            dither_algorithm: "floyd_steinberg".into(),
            calibration: "default".into(),
            panel_image_mode: "dithered".into(),
            sleep_start: String::new(),
            sleep_end: String::new(),
            setup_completed: false,
            last_refresh_trigger: String::new(),
            last_client_refresh: String::new(),
            language: String::new(),
            extra: Props::new(),
        }
    }
}

impl Settings {
    /// Nichts gesetzt. So sieht eine leere `settings.json` aus.
    pub(crate) fn unset() -> Self {
        Settings {
            display_type: String::new(),
            refresh_interval: 0,
            render_quality: String::new(),
            dither_algorithm: String::new(),
            calibration: String::new(),
            panel_image_mode: String::new(),
            ..Settings::default()
        }
    }

    /// Ersetzt fehlende oder von Hand verdorbene Werte wie `GetSettings` in
    /// Go: Im Zweifel wird aktualisiert, das Bild bleibt nie stehen. Die
    /// Cron-Angabe prüft `eink-schedule`.
    pub(crate) fn with_defaults(mut self) -> Self {
        if self.panel_image_mode != "original" {
            self.panel_image_mode.clear();
        }
        self.refresh_interval = self.refresh_interval.max(0);
        let mut d = Settings::default();
        for (field, default) in self.defaulted().into_iter().zip(d.defaulted()) {
            if field.is_empty() {
                field.clone_from(default);
            }
        }
        if self.refresh_interval == 0 {
            self.refresh_interval = d.refresh_interval;
        }
        if Lang::parse(&self.language).is_none() {
            self.language.clear();
        }
        if !valid_quiet(&self.sleep_start, &self.sleep_end) {
            self.sleep_start.clear();
            self.sleep_end.clear();
        }
        self
    }

    /// Lässt Vorgaben, die `old` nicht kannte, wieder weg. In der Datei steht
    /// damit nur, was jemand eingestellt hat; daran erkennt die Einrichtung
    /// ein unbenutztes Gerät.
    pub(crate) fn without_defaults(mut self, old: &Settings) -> Self {
        let mut old = old.clone();
        let mut d = Settings::default();
        for ((field, was), default) in self
            .defaulted()
            .into_iter()
            .zip(old.defaulted())
            .zip(d.defaulted())
        {
            if was.is_empty() && field == default {
                field.clear();
            }
        }
        self
    }

    fn defaulted(&mut self) -> [&mut String; 5] {
        [
            &mut self.display_type,
            &mut self.render_quality,
            &mut self.dither_algorithm,
            &mut self.calibration,
            &mut self.panel_image_mode,
        ]
    }

    /// Language of the display. Frames from before the setting stay German.
    pub fn lang(&self) -> Lang {
        Lang::parse(&self.language).unwrap_or_default()
    }

    /// Before the setup nobody has chosen: the screens show both languages.
    pub fn undecided(&self) -> bool {
        self.language.is_empty() && !self.setup_completed
    }

    pub fn display(&self) -> &'static DisplayProfile {
        DisplayProfile::get(&self.display_type)
    }
}

/// Beide leer oder zwei verschiedene Uhrzeiten `HH:MM`.
pub fn valid_quiet(start: &str, end: &str) -> bool {
    (start.is_empty() && end.is_empty()) || (is_hhmm(start) && is_hhmm(end) && start != end)
}

fn is_hhmm(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 5
        && b[2] == b':'
        && [0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit())
        && &s[..2] < "24"
        && &s[3..] < "60"
}

/// Antwortbaustein `display` von `GET /settings`, Werte aus `models/display.go`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DisplayProfile {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
    pub colors: &'static [&'static str],
    pub color_names: &'static [&'static str],
    pub driver: &'static str,
    pub refresh_sec: u32,
}

impl DisplayProfile {
    pub const ALL: [DisplayProfile; 2] = [
        DisplayProfile {
            kind: DISPLAY_7IN5_V2,
            name: "Waveshare 7.5\" V2 (Black/White)",
            width: 800,
            height: 480,
            colors: &["#000000", "#FFFFFF"],
            color_names: &["Black", "White"],
            driver: "epd7in5_V2",
            refresh_sec: 5,
        },
        DisplayProfile {
            kind: DISPLAY_7IN3_E,
            name: "Waveshare 7.3\" E (6-Color Spectra 6)",
            width: 800,
            height: 480,
            colors: &[
                "#000000", "#FFFFFF", "#FF0000", "#FFFF00", "#00FF00", "#0000FF",
            ],
            color_names: &["Black", "White", "Red", "Yellow", "Green", "Blue"],
            driver: "epd7in3e",
            refresh_sec: 25,
        },
    ];

    /// Unbekannte Typen ergeben wie in Go das Schwarz-Weiß-Panel.
    pub fn get(kind: &str) -> &'static DisplayProfile {
        static ALL: [DisplayProfile; 2] = DisplayProfile::ALL;
        ALL.iter().find(|p| p.kind == kind).unwrap_or(&ALL[0])
    }

    /// Modus, den jedes Exemplar dieses Panels beherrscht.
    pub fn base_mode(&self) -> PanelMode {
        if self.kind == DISPLAY_7IN3_E {
            PanelMode::Color6
        } else {
            PanelMode::Mono
        }
    }
}

/// `hass.json`. `Debug` verschweigt das Token.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HassConfig {
    pub base_url: String,
    pub token: String,
}

impl HassConfig {
    pub fn configured(&self) -> bool {
        !self.base_url.is_empty() && !self.token.is_empty()
    }
}

impl std::fmt::Debug for HassConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HassConfig")
            .field("base_url", &self.base_url)
            .field("token_set", &!self.token.is_empty())
            .finish()
    }
}

/// Einstellungen, die die Go-Version nicht kennt (`eink.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub version: u32,
    /// IANA-Name; leer = `TZ`, sonst Europe/Berlin.
    pub timezone: String,
    pub place: Option<Place>,
    /// Bundesland für Feiertage, leer = nur bundesweite.
    pub holiday_state: String,
    /// Geburtstage und Jahrestage; fehlt, solange niemand sie gepflegt hat.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub people: Option<Vec<crate::people::Person>>,
    pub panel_mode: PanelChoice,
    /// Fehlt in der Datei, solange selbst erkannt wird.
    #[serde(skip_serializing_if = "PanelType::is_auto")]
    pub panel_type: PanelType,
    /// Gemessene Graustufen, dunkel nach hell.
    pub gray_levels: Option<[u8; 4]>,
    pub rotate180: bool,
    /// WLAN-Stromsparen aus.
    pub fast_wifi: bool,
    pub device_name: String,
    pub auto_update: bool,
    #[serde(skip_serializing_if = "UpdateChannel::is_stable")]
    pub update_channel: UpdateChannel,
    /// Ob Uhren in der Ruhezeit `whenQuiet` zeigen.
    pub clock_quiet: bool,
    /// Im Heimnetz nicht auf der Cloud-Seite anzeigen.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub nearby_hidden: bool,
    /// Ob verbundene Rahmen Fotos und Seiten ansehen dürfen. Leer: noch nicht
    /// gefragt, bis dahin sehen sie nichts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frames_may_look: Option<bool>,
    /// Whether the frame reports counts and errors to the update service.
    /// Empty: nobody decided, then it does, a day after the hint can be seen.
    /// `true` is a consent, `false` stays off for good.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_reports: Option<bool>,
    /// Version of the text behind the consent. Missing beside a consent: `1`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_text: Option<String>,
    /// Someone closed the hint with “Got it”. That is no consent.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub usage_notice_seen: bool,
    #[serde(skip_serializing_if = "EnergyPrefs::is_empty")]
    pub energy: EnergyPrefs,
    #[serde(flatten)]
    pub extra: Props,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            version: 1,
            timezone: String::new(),
            place: None,
            holiday_state: String::new(),
            people: None,
            panel_mode: PanelChoice::Auto,
            panel_type: PanelType::Auto,
            gray_levels: None,
            rotate180: false,
            fast_wifi: false,
            device_name: "eink".into(),
            auto_update: true,
            update_channel: UpdateChannel::Stable,
            clock_quiet: true,
            nearby_hidden: false,
            frames_may_look: None,
            usage_reports: None,
            usage_text: None,
            usage_notice_seen: false,
            energy: EnergyPrefs::default(),
            extra: Props::new(),
        }
    }
}

/// Goes up when the hint about reporting names more or says it differently.
pub const USAGE_TEXT: &str = "2";

impl Prefs {
    /// For a file that is there but cannot be read: somebody may have switched
    /// reporting off in it, so it is off.
    pub fn unreadable() -> Prefs {
        Prefs { usage_reports: Some(false), ..Prefs::default() }
    }

    /// Notes which text a new consent is about; an old one keeps its own.
    pub fn note_consent(&mut self, old: &Prefs) {
        self.usage_text = match (self.usage_reports, old.usage_reports) {
            (Some(true), Some(true)) => old.usage_text.clone(),
            (Some(true), _) => Some(USAGE_TEXT.into()),
            _ => None,
        };
    }
}

/// Woher neue Versionen kommen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    /// Einige Tage nach dem Erscheinen.
    #[default]
    Stable,
    /// In der ersten Nacht.
    Preview,
}

impl UpdateChannel {
    pub fn is_stable(&self) -> bool {
        *self == Self::Stable
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

/// `Auto` = Schwarz-Weiß, bis jemand die Graustufen am Gerät bestätigt hat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelChoice {
    #[default]
    Auto,
    Mono,
    Gray4,
}
