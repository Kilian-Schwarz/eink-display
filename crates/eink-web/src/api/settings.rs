//! Einstellungen, der alte Client, Home Assistant, Vorlieben, Widgets.

use eink_core::say;
use std::time::Duration;

use axum::extract::{Path, Query, Request, State};
use axum::http::StatusCode;
use eink_core::people::{MAX_PEOPLE, Person};
use eink_core::settings::valid_quiet;
use eink_core::{
    Change, DisplayProfile, HassConfig, Prefs, Props, Settings, Store,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tokio::time::timeout;

use super::Ctx;
use crate::http::{blocking, lang, ok, read_body, ApiError, ApiResult, Json, MAX_JSON};

/// So lange hält `GET /api/refresh_status` die Anfrage offen.
const HOLD: Duration = Duration::from_secs(25);

fn settings_json(s: &Settings) -> Value {
    json!({
        "display_type": s.display_type,
        "display": s.display(),
        "refresh_interval": s.refresh_interval,
        "refresh_cron": s.refresh_cron,
        "render_quality": s.render_quality,
        "dither_algorithm": s.dither_algorithm,
        "calibration": s.calibration,
        "panel_image_mode": if s.panel_image_mode.is_empty() { "dithered" } else { &s.panel_image_mode },
        "sleep_start": s.sleep_start,
        "sleep_end": s.sleep_end,
        "language": s.lang().code(),
    })
}

pub async fn settings(State(ctx): State<Ctx>) -> ApiResult {
    ok(&settings_json(&ctx.app.store.settings()))
}

#[derive(Default, Deserialize)]
pub struct Update {
    display_type: Option<String>,
    refresh_interval: Option<i64>,
    refresh_cron: Option<String>,
    render_quality: Option<String>,
    dither_algorithm: Option<String>,
    calibration: Option<String>,
    panel_image_mode: Option<String>,
    sleep_start: Option<String>,
    sleep_end: Option<String>,
    setup_completed: Option<bool>,
    /// `de` or `en`, for the display.
    language: Option<String>,
}

pub async fn update_settings(State(ctx): State<Ctx>, Json(mut u): Json<Update>) -> ApiResult {
    let bad = |m: String| ApiError::old(StatusCode::BAD_REQUEST, m);
    // Leer heißt bei den Auswahlfeldern "unverändert".
    for field in [
        &mut u.display_type,
        &mut u.render_quality,
        &mut u.dither_algorithm,
        &mut u.calibration,
        &mut u.panel_image_mode,
    ] {
        field.take_if(|v| v.is_empty());
    }
    if let Some(kind) = &u.display_type {
        if !DisplayProfile::ALL.iter().any(|p| p.kind == kind) {
            return Err(bad("unknown display type".into()));
        }
    }
    let allowed: [(&Option<String>, &str, &[&str]); 4] = [
        (&u.render_quality, "render_quality", &["high", "medium", "fast"]),
        (&u.dither_algorithm, "dither_algorithm", &["floyd_steinberg", "atkinson"]),
        (&u.calibration, "calibration", &["default", "off"]),
        (&u.panel_image_mode, "panel_image_mode", &["dithered", "original"]),
    ];
    for (value, name, list) in allowed {
        if value.as_ref().is_some_and(|v| !list.contains(&v.as_str())) {
            return Err(bad(format!("invalid {name}")));
        }
    }
    if let Some(spec) = &mut u.refresh_cron {
        *spec = spec.trim().to_string();
        if !spec.is_empty() {
            let usable = spec.len() <= 200
                && matches!(eink_schedule::cron_next(spec, &ctx.local_now()), Ok(Some(_)));
            if !usable {
                return Err(bad("invalid refresh_cron".into()));
            }
        }
    }
    if u.language.as_ref().is_some_and(|l| eink_core::Lang::parse(l).is_none()) {
        return Err(bad("language must be de or en".into()));
    }
    if u.sleep_start.is_some() || u.sleep_end.is_some() {
        let old = ctx.app.store.settings();
        let start = u.sleep_start.as_ref().unwrap_or(&old.sleep_start);
        let end = u.sleep_end.as_ref().unwrap_or(&old.sleep_end);
        if !valid_quiet(start, end) {
            return Err(bad(
                "sleep_start and sleep_end must be two different times (HH:MM) or both empty".into(),
            ));
        }
    }
    let saved = ctx
        .write(move |store| {
            store.edit_settings(|s| {
                let set = |field: &mut String, value: Option<String>| {
                    if let Some(v) = value {
                        *field = v;
                    }
                };
                set(&mut s.display_type, u.display_type);
                if let Some(seconds) = u.refresh_interval.filter(|&n| n > 0) {
                    s.refresh_interval = seconds;
                    s.refresh_cron.clear();
                }
                set(&mut s.refresh_cron, u.refresh_cron);
                set(&mut s.render_quality, u.render_quality);
                set(&mut s.dither_algorithm, u.dither_algorithm);
                set(&mut s.calibration, u.calibration);
                set(&mut s.panel_image_mode, u.panel_image_mode);
                set(&mut s.sleep_start, u.sleep_start);
                set(&mut s.sleep_end, u.sleep_end);
                set(&mut s.language, u.language);
                // Nur in eine Richtung.
                s.setup_completed |= u.setup_completed == Some(true);
            })
        })
        .await?;
    ctx.changed(Change::Settings);
    ok(&settings_json(&saved))
}

pub async fn display_profiles() -> ApiResult {
    ok(&DisplayProfile::ALL)
}

fn rfc3339(t: jiff::Timestamp) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub async fn trigger_refresh(State(ctx): State<Ctx>, via: Option<axum::Extension<crate::away::Via>>) -> ApiResult {
    if via.is_some() {
        ctx.bremse.nehmen(ctx.app.clock.mono())?;
    }
    let ts = rfc3339(ctx.now());
    let stamp = ts.clone();
    ctx.write(move |s| s.edit_settings(|x| x.last_refresh_trigger = stamp)).await?;
    ctx.trigger.send_modify(|n| *n += 1);
    ctx.changed(Change::All);
    ok(&json!({ "status": "refresh_triggered", "timestamp": ts }))
}

/// Ob der alte Client neu laden soll, wie `GetRefreshStatus` in Go.
fn refresh_due(s: &Settings, now: &jiff::Zoned) -> Option<&'static str> {
    let time = |t: &str| t.parse::<jiff::Timestamp>().ok();
    if !s.last_refresh_trigger.is_empty() {
        let newer = match (time(&s.last_refresh_trigger), time(&s.last_client_refresh)) {
            _ if s.last_client_refresh.is_empty() => true,
            (Some(trigger), Some(client)) => trigger > client,
            _ => false,
        };
        if newer {
            return Some("manual");
        }
    }
    // Ein neues Gerät zeigt auch in der Ruhezeit sofort etwas.
    if s.last_client_refresh.is_empty() {
        return Some("interval");
    }
    if !s.sleep_start.is_empty() && eink_schedule::in_quiet(&s.sleep_start, &s.sleep_end, now) {
        return None;
    }
    let last = time(&s.last_client_refresh)?;
    let by_cron = (!s.refresh_cron.is_empty())
        .then(|| {
            let zoned = last.to_zoned(now.time_zone().clone());
            eink_schedule::cron_next(&s.refresh_cron, &zoned).ok().flatten()
        })
        .flatten();
    let next = match by_cron {
        Some(next) => next.timestamp(),
        None => last.checked_add(jiff::SignedDuration::from_secs(s.refresh_interval)).ok()?,
    };
    (next <= now.timestamp()).then_some("interval")
}

fn refresh_json(ctx: &Ctx) -> Value {
    let s = ctx.app.store.settings();
    let reason = refresh_due(&s, &ctx.local_now());
    json!({
        "should_refresh": reason.is_some(),
        "reason": reason.unwrap_or(""),
        "refresh_interval": s.refresh_interval,
        "last_trigger": s.last_refresh_trigger,
        "last_client_refresh": s.last_client_refresh,
    })
}

pub async fn refresh_status(State(ctx): State<Ctx>) -> ApiResult {
    let mut woken = ctx.trigger.subscribe();
    let mut status = refresh_json(&ctx);
    if status["should_refresh"] == false {
        let _ = timeout(HOLD, woken.changed()).await;
        status = refresh_json(&ctx);
    }
    ok(&status)
}

pub async fn client_heartbeat(State(ctx): State<Ctx>, request: Request) -> ApiResult {
    // Der Inhalt zählt nicht, die eigene Uhr gilt.
    read_body(request, MAX_JSON).await?;
    let ts = rfc3339(ctx.now());
    ctx.write(move |s| s.edit_settings(|x| x.last_client_refresh = ts)).await?;
    ok(&json!({ "ok": true }))
}

/// Nur `http(s)://Rechner…` ohne Zugangsdaten in der Adresse.
fn valid_base_url(url: &str) -> bool {
    let Some(rest) = ["http://", "https://"].iter().find_map(|p| url.strip_prefix(p)) else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    url.len() <= 500
        && !authority.is_empty()
        && !authority.starts_with(':')
        && !authority.contains('@')
        && url.chars().all(|c| !c.is_whitespace() && !c.is_control())
}

/// Zugang aus `EINK_HASS_URL`/`_TOKEN`; eine vorhandene `hass.json` gewinnt.
pub fn bootstrap_hass(store: &Store, url: &str, token: &str) {
    if url.is_empty() || token.is_empty() || store.hass().is_some() {
        return;
    }
    let config = HassConfig { base_url: url.into(), token: token.into() };
    if !valid_base_url(url) || store.set_hass(&config).is_err() {
        log::warn!("EINK_HASS_URL nicht übernommen");
    }
}

fn hass_json(c: &HassConfig) -> ApiResult {
    ok(&json!({
        "configured": c.configured(),
        "base_url": c.base_url,
        "token_set": !c.token.is_empty(),
    }))
}

pub async fn hass(State(ctx): State<Ctx>) -> ApiResult {
    hass_json(&ctx.app.store.hass().unwrap_or_default())
}

#[derive(Deserialize)]
pub struct HassBody {
    #[serde(default)]
    base_url: String,
    #[serde(default)]
    token: String,
}

pub async fn set_hass(State(ctx): State<Ctx>, Json(body): Json<HassBody>) -> ApiResult {
    // Beides leer: Verbindung entfernen.
    if body.base_url.is_empty() && body.token.is_empty() {
        ctx.write(|s| s.set_hass(&HassConfig::default())).await?;
        ctx.changed(Change::Hass);
        return hass_json(&HassConfig::default());
    }
    if !valid_base_url(&body.base_url) || body.token.len() > 2000 {
        return Err(ApiError::old(StatusCode::BAD_REQUEST, "invalid Home Assistant configuration"));
    }
    let old = ctx.app.store.hass().unwrap_or_default();
    // Das gespeicherte Token geht nie an eine andere Adresse.
    let token = if body.token.is_empty() && body.base_url == old.base_url {
        old.token
    } else {
        body.token
    };
    let config = HassConfig { base_url: body.base_url, token };
    let new = config.clone();
    ctx.write(move |s| s.set_hass(&new)).await?;
    ctx.changed(Change::Hass);
    hass_json(&config)
}

#[derive(Deserialize)]
pub struct Kind {
    #[serde(default)]
    kind: String,
}

/// Geräte zum Aussuchen. Antwort ohne Zugang und Adresse.
pub async fn hass_entities(State(ctx): State<Ctx>, Query(q): Query<Kind>) -> ApiResult {
    let lookup = ctx.app.lookup.clone();
    let list = blocking(move || lookup.hass_entities(&q.kind)).await??;
    ok(&json!({ "entities": list }))
}

pub async fn prefs(State(ctx): State<Ctx>) -> ApiResult {
    ok(&ctx.app.store.prefs())
}

fn valid_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && b.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        && !b.starts_with(b"-")
        && !b.ends_with(b"-")
}

pub fn valid_prefs(p: &Prefs) -> Result<(), eink_core::Say> {
    if !p.timezone.is_empty() && jiff::tz::TimeZone::get(&p.timezone).is_err() {
        return Err(say!(de: "Diese Zeitzone kennt der Rahmen nicht.", en: "The frame doesn’t know this time zone."));
    }
    if !valid_name(&p.device_name) {
        return Err(say!(de: "Der Name darf nur Buchstaben ohne Umlaute, Ziffern und Bindestriche enthalten.", en: "The name may only contain letters without accents, digits, and hyphens."));
    }
    if p.place.as_ref().is_some_and(|l| {
        !(-90.0..=90.0).contains(&l.lat) || !(-180.0..=180.0).contains(&l.lon) || l.name.len() > 200
    }) {
        return Err(say!(de: "Dieser Ort passt nicht.", en: "This place doesn’t work."));
    }
    if p.holiday_state.len() > 8 {
        return Err(say!(de: "Dieses Bundesland kennt der Rahmen nicht.", en: "The frame doesn’t know this German state."));
    }
    if let Some(people) = &p.people {
        if people.len() > MAX_PEOPLE {
            return Err(say!(de: "Mehr als 200 Einträge passen nicht in die Liste.", en: "No more than 200 entries fit in the list."));
        }
        if !people.iter().all(Person::valid) {
            return Err(say!(de: "Ein Eintrag passt nicht. Prüfe Name, Tag und Jahr.", en: "One entry doesn’t work. Check the name, day, and year."));
        }
    }
    if !p.energy.valid() {
        return Err(say!(de: "Die Angaben zum Strom passen nicht.", en: "The power details don’t work."));
    }
    if p.gray_levels.is_some_and(|g| g.windows(2).any(|w| w[0] >= w[1])) {
        return Err(say!(de: "Die Graustufen müssen von dunkel nach hell steigen.", en: "The gray levels must go from dark to light."));
    }
    Ok(())
}

pub async fn patch_prefs(
    State(ctx): State<Ctx>,
    Json(patch): Json<Map<String, Value>>,
) -> ApiResult {
    // Erst unter der Schreibsperre einfügen: Zwei Handys zugleich nähmen sich sonst Änderungen weg.
    let saved = ctx.edit_prefs(move |p| {
        *p = patched(p, patch)?;
        Ok(())
    });
    let saved = saved.await?;
    ctx.changed(Change::Settings);
    ok(&saved)
}

/// Übernimmt nur die genannten Felder.
fn patched(old: &Prefs, patch: Map<String, Value>) -> ApiResult<Prefs> {
    let Value::Object(mut all) = serde_json::to_value(old).map_err(ApiError::internal)? else {
        return Err(ApiError::internal("eink.json is not an object"));
    };
    for (key, value) in patch {
        if key != "version" {
            all.insert(key, value);
        }
    }
    let mut new: Prefs = serde_json::from_value(Value::Object(all))
        .map_err(|_| ApiError::invalid(say!(de: "Diese Angaben passen nicht.", en: "These details don’t work.")))?;
    // Ein früher gespeicherter Name mit Umlaut darf andere Änderungen nicht aufhalten.
    if new.device_name == old.device_name && !valid_name(&new.device_name) {
        new.device_name = eink_device::identity::hostname(&new.device_name).unwrap_or_else(|| "eink".into());
    }
    // Unbekannte Felder wandern sonst unbegrenzt in die Datei.
    if new.extra != old.extra {
        return Err(ApiError::invalid(say!(de: "Diese Einstellung gibt es nicht.", en: "This setting doesn’t exist.")));
    }
    valid_prefs(&new).map_err(ApiError::invalid)?;
    new.note_consent(old);
    Ok(new)
}

#[derive(Deserialize)]
pub struct Search {
    #[serde(default)]
    q: String,
}

pub async fn location_search(State(ctx): State<Ctx>, Query(s): Query<Search>) -> ApiResult {
    if s.q.trim().is_empty() || s.q.len() > 200 {
        return ok(&json!([]));
    }
    let lookup = ctx.app.lookup.clone();
    ok(&blocking(move || lookup.search_places(&s.q)).await?)
}

#[derive(Deserialize)]
pub struct Widget {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    properties: Props,
}

pub async fn widget_content(State(ctx): State<Ctx>, Json(w): Json<Widget>) -> ApiResult {
    let lookup = ctx.app.lookup.clone();
    let content = blocking(move || lookup.widget_content(&w.kind, &w.properties))
        .await?
        .ok_or_else(|| ApiError::old(StatusCode::BAD_REQUEST, "unsupported widget type"))?;
    ok(&json!({ "content": content }))
}

type Layouts = &'static [(&'static str, &'static str, &'static str)];

const CUSTOM: (&str, &str, &str) =
    ("custom", "Eigenes Format", "Aus Platzhaltern selbst zusammengestellt");

fn layouts(kind: &str) -> (Layouts, &'static [&'static str]) {
    match kind {
        "widget_clock" => (
            &[
                ("digital_large", "Große Uhr", "Nur die Uhrzeit, groß"),
                ("digital_with_seconds", "Uhrzeit", "Wie die große Uhr, Sekunden zeigt das Display nicht"),
                ("digital_with_date", "Uhr mit Datum", "Uhrzeit und Datum"),
                ("date_only", "Nur Datum", "Datum ohne Uhrzeit"),
                ("full", "Ausführlich", "Wochentag, Datum und Uhrzeit"),
                CUSTOM,
            ],
            &["%HH%", "%hh%", "%MM%", "%SS%", "%dd%", "%mm%", "%yyyy%", "%WEEKDAY%",
              "%WEEKDAY_SHORT%", "%MONTH_NAME%", "%AMPM%"],
        ),
        "widget_weather" => (
            &[
                ("compact", "Knapp", "Symbol und Temperatur"),
                ("standard", "Normal", "Temperatur und Beschreibung"),
                ("detailed", "Ausführlich", "Alle Wetterangaben"),
                ("minimal", "Nur Temperatur", "Nur die Temperatur"),
                CUSTOM,
            ],
            &["%temperature%", "%feels_like%", "%description%", "%humidity%", "%wind_speed%",
              "%icon%", "%temp_min%", "%temp_max%"],
        ),
        "widget_forecast" => (
            &[
                ("vertical", "Untereinander", "Die Tage untereinander"),
                ("compact_row", "Knapp", "Eine Zeile je Tag"),
                ("detailed_list", "Ausführlich", "Tag, Höchst- und Tiefstwert, Beschreibung"),
                CUSTOM,
            ],
            &["%day_name%", "%temp_min%", "%temp_max%", "%description%"],
        ),
        "widget_calendar" => (
            &[
                ("list", "Liste", "Zeit und Titel je Termin"),
                ("agenda", "Nach Tagen", "Termine nach Datum gruppiert"),
                ("compact", "Die nächsten drei", "Nur die nächsten drei Termine"),
                ("detailed", "Mit Ort", "Zusätzlich der Ort"),
                CUSTOM,
            ],
            &["%next_event%", "%next_time%", "%event_count%"],
        ),
        "widget_news" => (
            &[
                ("headlines", "Schlagzeilen", "Nur die Überschriften"),
                ("summary", "Mit Text", "Überschrift und Kurztext"),
                ("single", "Eine groß", "Die neueste Meldung groß"),
                CUSTOM,
            ],
            &["%headline_1%", "%headline_2%", "%headline_3%"],
        ),
        "widget_system" => (
            &[
                ("vertical", "Untereinander", "Jeder Wert in einer Zeile"),
                ("horizontal", "Nebeneinander", "Alle Werte in einer Zeile"),
                ("compact", "Nur Werte", "Ohne Beschriftung"),
                CUSTOM,
            ],
            &["%cpu%", "%memory%", "%temperature%", "%uptime%", "%hostname%"],
        ),
        "widget_timer" => (
            &[
                ("countdown_large", "Groß", "Der ganze Countdown"),
                ("countdown_compact", "Knapp", "Kurze Schreibweise"),
                ("label_above", "Mit Titel darüber", "Titel oben, Countdown darunter"),
                ("days_only", "Nur Tage", "Nur die verbleibenden Tage"),
                CUSTOM,
            ],
            &["%days%", "%hours%", "%minutes%", "%seconds%", "%total_hours%", "%label%"],
        ),
        "widget_progress" => (
            &[
                ("bar", "Balken", "Nur der Balken"),
                ("percent", "Prozent", "Nur die Prozentzahl"),
                ("bar_percent", "Balken mit Prozent", "Balken und Prozentzahl"),
                ("count", "Anzahl", "Vergangene Tage des Zeitraums"),
                ("full", "Alles", "Anzahl, Balken und Prozent"),
                CUSTOM,
            ],
            &["%bar%", "%percent%", "%current%", "%total%", "%remaining%", "%period%"],
        ),
        "widget_holidays" => (
            &[
                ("next", "Nächster Feiertag", "Name und Datum"),
                ("next_countdown", "Mit Countdown", "Dazu die verbleibenden Tage"),
                ("list", "Liste", "Die nächsten Feiertage, einer je Zeile"),
                CUSTOM,
            ],
            &["%name%", "%date%", "%weekday%", "%days%", "%state%"],
        ),
        _ => (&[("default", "Normal", "Die übliche Darstellung")], &[]),
    }
}

/// English for the names and descriptions in the tables above.
fn layout_text(de: &'static str) -> eink_core::Say {
    let en = match de {
        "Eigenes Format" => "Custom format",
        "Aus Platzhaltern selbst zusammengestellt" => "Put together from placeholders",
        "Große Uhr" => "Large clock",
        "Nur die Uhrzeit, groß" => "Just the time, large",
        "Uhrzeit" => "Time",
        "Wie die große Uhr, Sekunden zeigt das Display nicht" => "Like the large clock, the display doesn’t show seconds",
        "Uhr mit Datum" => "Clock with date",
        "Uhrzeit und Datum" => "Time and date",
        "Nur Datum" => "Date only",
        "Datum ohne Uhrzeit" => "Date without time",
        "Ausführlich" => "Detailed",
        "Wochentag, Datum und Uhrzeit" => "Weekday, date, and time",
        "Knapp" => "Short",
        "Symbol und Temperatur" => "Icon and temperature",
        "Normal" => "Standard",
        "Temperatur und Beschreibung" => "Temperature and description",
        "Alle Wetterangaben" => "All weather details",
        "Nur Temperatur" => "Temperature only",
        "Nur die Temperatur" => "Just the temperature",
        "Untereinander" => "Stacked",
        "Die Tage untereinander" => "The days one below the other",
        "Eine Zeile je Tag" => "One line per day",
        "Tag, Höchst- und Tiefstwert, Beschreibung" => "Day, high and low, description",
        "Liste" => "List",
        "Zeit und Titel je Termin" => "Time and title for each event",
        "Nach Tagen" => "By day",
        "Termine nach Datum gruppiert" => "Events grouped by date",
        "Die nächsten drei" => "Next three",
        "Nur die nächsten drei Termine" => "Only the next three events",
        "Mit Ort" => "With place",
        "Zusätzlich der Ort" => "Adds the place",
        "Schlagzeilen" => "Headlines",
        "Nur die Überschriften" => "Just the headlines",
        "Mit Text" => "With text",
        "Überschrift und Kurztext" => "Headline and short text",
        "Eine groß" => "One large",
        "Die neueste Meldung groß" => "The latest story, large",
        "Jeder Wert in einer Zeile" => "Each value on its own line",
        "Nebeneinander" => "Side by side",
        "Alle Werte in einer Zeile" => "All values in one line",
        "Nur Werte" => "Values only",
        "Ohne Beschriftung" => "Without labels",
        "Groß" => "Large",
        "Der ganze Countdown" => "The full countdown",
        "Kurze Schreibweise" => "Short form",
        "Mit Titel darüber" => "Title above",
        "Titel oben, Countdown darunter" => "Title on top, countdown below",
        "Nur Tage" => "Days only",
        "Nur die verbleibenden Tage" => "Just the days left",
        "Balken" => "Bar",
        "Nur der Balken" => "Just the bar",
        "Prozent" => "Percent",
        "Nur die Prozentzahl" => "Just the percentage",
        "Balken mit Prozent" => "Bar with percent",
        "Balken und Prozentzahl" => "Bar and percentage",
        "Anzahl" => "Count",
        "Vergangene Tage des Zeitraums" => "Days passed in the period",
        "Alles" => "Everything",
        "Anzahl, Balken und Prozent" => "Count, bar, and percent",
        "Nächster Feiertag" => "Next holiday",
        "Name und Datum" => "Name and date",
        "Mit Countdown" => "With countdown",
        "Dazu die verbleibenden Tage" => "Also the days left",
        "Die nächsten Feiertage, einer je Zeile" => "The next holidays, one per line",
        "Die übliche Darstellung" => "The usual look",
        other => other,
    };
    eink_core::Say::new(de, en)
}

pub async fn widget_layouts(Path(kind): Path<String>) -> ApiResult {
    let (layouts, placeholders) = layouts(&kind);
    let layouts: Vec<Value> = layouts
        .iter()
        .map(|(id, name, description)| {
            json!({ "id": id, "name": layout_text(name).get(lang()), "description": layout_text(description).get(lang()) })
        })
        .collect();
    ok(&json!({ "layouts": layouts, "placeholders": placeholders }))
}
