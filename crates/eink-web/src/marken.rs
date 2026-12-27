//! Geheime Angaben in Seiten (Adressen von Kalendern, Abholtage, Koordinaten)
//! verlassen das Haus nie. Unterwegs steht dort eine Marke; kommt sie zurück,
//! setzt der Rahmen den Wert wieder ein. Eine Marke gilt nur im selben Feld
//! desselben Elements derselben Seite und nur für die Person, die sie bekam.
//!
//! Der Rahmen merkt sich die herausgegebenen Werte und schickt nur deren
//! verschlüsselte Nummer. Jede Marke ist neu gewürfelt: Zwei gleiche Werte sind
//! daran nicht zu erkennen, auch nicht, ob ein geratener stimmt. Nach einem
//! Neustart gelten alte Marken nicht mehr, die Oberfläche lädt die Seite dann neu.

use std::collections::HashMap;
use std::sync::Mutex;

use eink_core::VON_UNTERWEGS;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305, NONCE_LEN};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Map, Value};

use crate::api::share::leads_home;
use crate::away::{address, clean, SECRET_FIELDS};

pub const VOR: &str = "eink-marke-";
/// So viele Bytes an Werten bleiben für alle zusammen gemerkt.
const PLATZ: usize = 512 << 10;
/// Was ein Eintrag neben seinem Inhalt etwa belegt.
const EINTRAG: usize = 200;

#[derive(Debug, PartialEq, Eq)]
pub enum Fehler {
    /// Die Marke passt nicht hierher.
    Unbekannt,
    /// Eine Adresse im Heimnetz.
    NurOeffentlich,
    /// WLAN-Code, anderes Gerät von Home Assistant, anderer Teil einer verborgenen Adresse.
    NurZuhause,
}

/// Wo ein Wert steht.
#[derive(Clone, Copy)]
struct Ort<'a> {
    person: &'a str,
    seite: &'a str,
    element: &'a str,
    art: &'a str,
}

/// Ein herausgegebener Wert. `dazu`: bei „Wert aus dem Internet“ der Teil, der
/// mit dieser Adresse zusammen gespeichert war.
struct Wert {
    person: String,
    /// Prüfsumme über Stelle, Wert und `dazu`.
    summe: String,
    ort: String,
    wert: Value,
    dazu: Option<String>,
    benutzt: u64,
    bytes: usize,
}

#[derive(Default)]
struct Gemerkt {
    werte: HashMap<u64, Wert>,
    nummern: HashMap<String, u64>,
    /// Belegter Platz je Person.
    belegt: HashMap<String, usize>,
    naechste: u64,
    zeit: u64,
}

impl Gemerkt {
    fn nummer(&mut self, person: &str, ort: String, wert: Value, dazu: Option<String>) -> u64 {
        self.zeit += 1;
        let text = serde_json::json!([ort, wert, dazu]).to_string();
        let summe = crate::auth::digest(&text);
        if let Some(nr) = self.nummern.get(&summe) {
            if let Some(w) = self.werte.get_mut(nr) {
                w.benutzt = self.zeit;
            }
            return *nr;
        }
        let nr = self.naechste;
        self.naechste += 1;
        let bytes = text.len() + EINTRAG;
        *self.belegt.entry(person.to_string()).or_default() += bytes;
        self.nummern.insert(summe.clone(), nr);
        self.werte.insert(nr, Wert { person: person.to_string(), summe, ort, wert, dazu, benutzt: self.zeit, bytes });
        if self.belegt.values().sum::<usize>() > PLATZ {
            self.aufraeumen();
        }
        nr
    }

    /// Auf drei Viertel, damit das nicht bei jedem Wert nötig ist. Gekürzt wird
    /// bei denen, die am meisten belegen: Wer viel speichert, verdrängt nur sich.
    fn aufraeumen(&mut self) {
        let mut mengen: Vec<usize> = self.belegt.values().copied().collect();
        mengen.sort_unstable();
        let (mut rest, mut offen, mut jeder) = (PLATZ / 4 * 3, mengen.len(), 0);
        for m in mengen {
            jeder = rest / offen;
            if m > jeder {
                break;
            }
            rest -= m;
            offen -= 1;
        }
        let mut alle: Vec<(u64, u64)> = self.werte.iter().map(|(nr, w)| (w.benutzt, *nr)).collect();
        alle.sort_unstable();
        for (_, nr) in alle {
            let Some(w) = self.werte.get(&nr) else { continue };
            let Some(belegt) = self.belegt.get_mut(&w.person).filter(|b| **b > jeder) else { continue };
            *belegt -= w.bytes;
            self.nummern.remove(&w.summe);
            self.werte.remove(&nr);
        }
        self.belegt.retain(|_, b| *b > 0);
    }
}

pub struct Marken {
    schluessel: LessSafeKey,
    gemerkt: Mutex<Gemerkt>,
}

/// Feld eines Elements. Alte und neue Schreibweise des ersten Kalenders sind dasselbe.
fn stelle(ort: Ort, feld: &str) -> String {
    let feld = match (ort.art, feld) {
        ("widget_calendar", "icalUrl") => "calendars[].icalUrl",
        _ => feld,
    };
    serde_json::json!([ort.person, ort.seite, ort.element, ort.art, feld]).to_string()
}

impl Marken {
    pub fn new() -> Self {
        let mut roh = [0; 32];
        SystemRandom::new().fill(&mut roh).expect("Zufall");
        let schluessel = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &roh).expect("32 Byte"));
        Marken { schluessel, gemerkt: Mutex::default() }
    }

    /// Ohne Zufall gibt es keine Marke; der Text danach gilt nirgends.
    fn marke(&self, ort: Ort, feld: &str, wert: Value, dazu: Option<String>) -> String {
        let nr = crate::auth::lock(&self.gemerkt).nummer(ort.person, stelle(ort, feld), wert, dazu);
        let (mut nonce, mut text) = ([0; NONCE_LEN], nr.to_be_bytes().to_vec());
        let zu = SystemRandom::new().fill(&mut nonce).is_ok()
            && self.schluessel.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut text).is_ok();
        if !zu {
            return VOR.to_string();
        }
        nonce.iter().chain(&text).fold(VOR.to_string(), |s, b| s + &format!("{b:02x}"))
    }

    /// Der Wert zu einer Marke, falls sie an diese Stelle gehört.
    fn wert(&self, marke: &str, ort: Ort, feld: &str) -> Result<(Value, Option<String>), Fehler> {
        let nummer = || {
            let hex = marke.strip_prefix(VOR).filter(|h| h.len() == 2 * (NONCE_LEN + 8 + 16) && h.is_ascii())?;
            let mut roh = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok()).collect::<Option<Vec<u8>>>()?;
            let mut text = roh.split_off(NONCE_LEN);
            let nonce = Nonce::try_assume_unique_for_key(&roh).ok()?;
            let klar = self.schluessel.open_in_place(nonce, Aad::empty(), &mut text).ok()?;
            Some(u64::from_be_bytes((*klar).try_into().ok()?))
        };
        let nr = nummer().ok_or(Fehler::Unbekannt)?;
        let mut gemerkt = crate::auth::lock(&self.gemerkt);
        gemerkt.zeit += 1;
        let zeit = gemerkt.zeit;
        let w = gemerkt.werte.get_mut(&nr).filter(|w| w.ort == stelle(ort, feld)).ok_or(Fehler::Unbekannt)?;
        w.benutzt = zeit;
        Ok((w.wert.clone(), w.dazu.clone()))
    }

    fn verdecken(&self, v: &mut Value, ort: Ort, feld: &str, dazu: &str) {
        let leer = matches!(v, Value::Null | Value::Bool(_)) || v.as_str() == Some("");
        if leer {
            return;
        }
        if geheim(ort.art, feld, v) {
            let wert = std::mem::take(v);
            if !ort.person.is_empty() {
                let dazu = (ort.art == "widget_custom" && feld == "url").then(|| dazu.to_string());
                *v = Value::String(self.marke(ort, feld, wert, dazu));
            }
            return;
        }
        match v {
            Value::Object(m) => m.iter_mut().for_each(|(k, v)| self.verdecken(v, ort, &unter(feld, k), dazu)),
            Value::Array(a) => a.iter_mut().for_each(|v| self.verdecken(v, ort, &format!("{feld}[]"), dazu)),
            _ => {}
        }
    }

    /// Macht eine Antwort bereit für unterwegs. Ohne `person` (Gäste) gibt es auch keine Marken.
    pub fn hinaus(&self, v: &mut Value, person: Option<&str>) {
        match v {
            Value::Object(m) if m.get("elements").is_some_and(Value::is_array) => {
                let zu = wlan(&m["elements"]);
                let seite = text(m, "id");
                let mut elemente = m.remove("elements").unwrap_or_default();
                if zu {
                    elemente = Value::Array(Vec::new());
                }
                m.values_mut().for_each(|v| self.hinaus(v, person));
                for el in elemente.as_array_mut().into_iter().flatten() {
                    let Value::Object(el) = el else {
                        *el = Value::Null;
                        continue;
                    };
                    let (element, art) = (text(el, "id"), text(el, "type"));
                    let mut props = el.remove("properties").unwrap_or_default();
                    let ort = Ort { person: person.unwrap_or_default(), seite: &seite, element: &element, art: &art };
                    let pfad = props["jsonPath"].as_str().unwrap_or_default().to_string();
                    self.verdecken(&mut props, ort, "", &pfad);
                    if person.is_none() {
                        clean(&mut props);
                    }
                    el.values_mut().for_each(clean);
                    el.insert("properties".into(), props);
                }
                m.insert("elements".into(), elemente);
                if zu {
                    m.insert("nur_zuhause".into(), Value::Bool(true));
                }
            }
            Value::Object(m) => {
                for (k, v) in m {
                    if SECRET_FIELDS.contains(&k.as_str()) && !v.is_null() {
                        *v = Value::Null;
                    } else {
                        self.hinaus(v, person);
                    }
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|v| self.hinaus(v, person)),
            v => clean(v),
        }
    }

    /// Eine Seite aus einer Anfrage: Marken durch die gespeicherten Werte
    /// ersetzen, neue Adressen prüfen. `seite`: wo die Marken herstammen dürfen.
    pub fn herein(&self, person: &str, seite: Option<&str>, elemente: &mut Value) -> Result<(), Fehler> {
        if wlan(elemente) {
            return Err(Fehler::NurZuhause);
        }
        for el in elemente.as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
            let (element, art) = (text(el, "id"), text(el, "type"));
            let Some(props) = el.get_mut("properties") else { continue };
            self.element(person, seite.unwrap_or_default(), &element, &art, props)?;
        }
        if enthaelt(elemente) { Err(Fehler::Unbekannt) } else { Ok(()) }
    }

    /// Wie [`Marken::herein`] für ein einzelnes Element.
    pub fn element(&self, person: &str, seite: &str, element: &str, art: &str, props: &mut Value) -> Result<(), Fehler> {
        let mut verborgen = None;
        self.einsetzen(props, Ort { person, seite, element, art }, "", &mut verborgen)?;
        // Bleibt die Adresse verborgen, bleibt auch, was davon gezeigt wird.
        // Sonst ließe sich ihre ganze Antwort durchsehen.
        match verborgen {
            Some(teil) if props["jsonPath"].as_str().unwrap_or_default() != teil => Err(Fehler::NurZuhause),
            _ => Ok(()),
        }
    }

    fn einsetzen(&self, v: &mut Value, ort: Ort, feld: &str, verborgen: &mut Option<String>) -> Result<(), Fehler> {
        match v {
            Value::String(s) if s.contains(VOR) => {
                let (wert, dazu) = self.wert(s, ort, feld)?;
                *v = wert;
                if dazu.is_some() {
                    *verborgen = dazu;
                }
            }
            Value::String(s) if !s.trim().is_empty() => match feld.rsplit('.').next().unwrap_or(feld) {
                "icalUrl" | "icalurl" | "feedUrl" | "url" => *s = oeffentlich(s)?,
                "entityId" => return Err(Fehler::NurZuhause),
                _ => {}
            },
            Value::Object(m) => {
                for (k, v) in m {
                    self.einsetzen(v, ort, &unter(feld, k), verborgen)?;
                }
            }
            Value::Array(a) => {
                for v in a {
                    self.einsetzen(v, ort, &format!("{feld}[]"), verborgen)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn unter(feld: &str, k: &str) -> String {
    if feld.is_empty() { k.to_string() } else { format!("{feld}.{k}") }
}

fn text(m: &Map<String, Value>, k: &str) -> String {
    m.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn geheim(art: &str, feld: &str, v: &Value) -> bool {
    let name = feld.rsplit('.').next().unwrap_or(feld);
    match (art, feld) {
        // Die Liste selbst bleibt sichtbar, damit man sie umsortieren kann.
        (_, "calendars") if v.is_array() => false,
        // Das Kürzel steht auf dem Bild, der Name nicht.
        (_, "calendars[].name") | ("widget_hass", "entityId") | ("widget_custom", "jsonPath") => true,
        // Steht so auf dem Bild, auch wenn eine Adresse darin vorkommt.
        ("text", "text" | "content") | ("widget_qr", "content") => false,
        _ => SECRET_FIELDS.contains(&name) || v.as_str().is_some_and(address),
    }
}

/// Wie `Design::has_wifi_code`, auch wenn der Rest nicht lesbar ist.
fn wlan(elemente: &Value) -> bool {
    elemente.as_array().into_iter().flatten().any(|e| {
        let p = &e["properties"];
        let code = p["content"].as_str().unwrap_or_default().trim_start();
        p.get("qrOf").is_some() || p.get("wifi").is_some() || code.get(..5).is_some_and(|c| c.eq_ignore_ascii_case("wifi:"))
    })
}

fn enthaelt(v: &Value) -> bool {
    match v {
        Value::String(s) => s.contains(VOR),
        Value::Array(a) => a.iter().any(enthaelt),
        Value::Object(m) => m.iter().any(|(k, v)| k.contains(VOR) || enthaelt(v)),
        _ => false,
    }
}

/// Eine neue Adresse von unterwegs. Der Name wird erst beim Abruf aufgelöst;
/// der Zusatz sorgt dafür, dass dabei nie ein Ziel im Heimnetz gilt.
fn oeffentlich(roh: &str) -> Result<String, Fehler> {
    let url = roh.trim().split('#').next().unwrap_or_default();
    if leads_home(url) || address(url.split_once("://").map_or(url, |(_, r)| r)) {
        return Err(Fehler::NurOeffentlich);
    }
    Ok(format!("{url}{VON_UNTERWEGS}"))
}

impl Default for Marken {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
