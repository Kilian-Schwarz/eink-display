use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

use eink_core::{Canvas, DesignPatch, Element, Store};
use serde_json::json;

use super::*;

const ICH: &str = "anna";
const A: &str = "https://a.example/geheim-1.ics";
const B: &str = "http://192.168.7.44/geheim-2.ics";

struct Haus {
    dir: std::path::PathBuf,
    store: Store,
    marken: Marken,
}

fn haus() -> Haus {
    static NR: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("eink-marken-{}-{}", std::process::id(), NR.fetch_add(1, SeqCst)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir).unwrap();
    Haus { dir, store, marken: Marken::new() }
}

impl Drop for Haus {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn el(id: &str, art: &str, props: Value) -> Value {
    json!({ "id": id, "type": art, "properties": props })
}

fn elemente(v: Value) -> Vec<Element> {
    serde_json::from_value(v).unwrap()
}

impl Haus {
    fn seite(&self, v: Value) -> String {
        self.store.create_design("Küche", elemente(v), Canvas::default(), jiff::Timestamp::now()).unwrap().id
    }

    fn unterwegs(&self, id: &str, gast: bool) -> Value {
        let mut v = json!(*self.store.design(id).unwrap());
        self.marken.hinaus(&mut v, (!gast).then_some(ICH));
        v
    }

    /// Wie Speichern: einsetzen und ablegen.
    fn speichern(&self, id: &str, mut v: Value) -> Result<Value, Fehler> {
        self.marken.herein(ICH, Some(id), &mut v)?;
        let patch = DesignPatch { elements: Some(elemente(v.clone())), ..Default::default() };
        self.store.update_design(id, patch, jiff::Timestamp::now()).unwrap();
        Ok(v)
    }
}

fn kalender() -> Value {
    json!([
        el("k", "widget_calendar", json!({ "title": "Termine", "icalUrl": A,
            "calendars": [{ "name": "geheim-3", "mark": "L" }, { "icalUrl": B, "name": "geheim-4", "mark": "M" }] })),
        el("m", "widget_pickups", json!({ "layout": "list", "pickups": [{ "day": "2027-01-04", "title": "geheim-5" }] })),
        el("w", "widget_weather", json!({ "latitude": 52.3759, "longitude": 9.732, "locationName": "Hannover" })),
        el("h", "widget_hass", json!({ "entityId": "sensor.geheim_6", "label": "Flur" })),
        el("c", "widget_custom", json!({ "url": "http://192.168.7.44/geheim-7", "jsonPath": "a.geheim-8" })),
        el("t", "text", json!({ "text": "Hallo", "neu": "http://geheim-9.example" })),
    ])
}

#[test]
fn nothing_secret_leaves_and_nothing_is_lost() {
    let h = haus();
    let id = h.seite(kalender());
    let vorher = json!(h.store.design(&id).unwrap().elements);
    let draussen = h.unterwegs(&id, false);
    let text = draussen.to_string();
    for wort in ["geheim", "192.168", "52.37", "9.732", "2027-01"] {
        assert!(!text.contains(wort), "{wort}: {text}");
    }
    assert!(["Hannover", "Flur", "Termine", "\"L\"", "Hallo"].iter().all(|w| text.contains(w)), "{text}");
    let gast = h.unterwegs(&id, true).to_string();
    assert!(!gast.contains(VOR) && !gast.contains("geheim") && !gast.contains("52.37"), "{gast}");

    h.speichern(&id, draussen["elements"].clone()).unwrap();
    assert_eq!(json!(h.store.design(&id).unwrap().elements), vorher);
}

#[test]
fn calendars_can_be_sorted_removed_and_brought_back() {
    let h = haus();
    let id = h.seite(kalender());
    let mut v = h.unterwegs(&id, false)["elements"].clone();
    let p = v[0]["properties"].clone();
    let (eins, zwei) = (p["icalUrl"].clone(), p["calendars"][1]["icalUrl"].clone());
    let (n1, n2) = (p["calendars"][0]["name"].clone(), p["calendars"][1]["name"].clone());

    // Umsortieren: Die Oberfläche legt den ersten in `icalUrl` ab.
    v[0]["properties"]["icalUrl"] = zwei.clone();
    v[0]["properties"]["calendars"] = json!([{ "name": n2, "mark": "M" }, { "icalUrl": eins, "name": n1, "mark": "L" }]);
    let da = h.speichern(&id, v.clone()).unwrap();
    assert_eq!((&da[0]["properties"]["icalUrl"], &da[0]["properties"]["calendars"][1]["icalUrl"]), (&json!(B), &json!(A)));

    // Einen entfernen und einen neuen dazu, dann das Entfernen zurücknehmen.
    let neu = "webcal://neu.example/x.ics";
    v[0]["properties"]["calendars"] = json!([{ "name": n2, "mark": "M" }, { "icalUrl": neu, "name": "Neu", "mark": "N" }]);
    let da = h.speichern(&id, v.clone()).unwrap();
    assert!(!da.to_string().contains(A), "{da}");
    assert_eq!(da[0]["properties"]["calendars"][1]["icalUrl"], format!("{neu}{VON_UNTERWEGS}"));
    v[0]["properties"]["calendars"].as_array_mut().unwrap().push(json!({ "icalUrl": eins, "name": n1, "mark": "L" }));
    let da = h.speichern(&id, v).unwrap();
    assert_eq!(da[0]["properties"]["calendars"][2], json!({ "icalUrl": A, "name": "geheim-3", "mark": "L" }));
}

#[test]
fn a_mark_works_nowhere_else() {
    let h = haus();
    let id = h.seite(kalender());
    let andere = h.seite(kalender());
    let gut = h.unterwegs(&id, false)["elements"].clone();
    let marke = gut[0]["properties"]["icalUrl"].clone();
    let m = marke.as_str().unwrap();
    let nein = |seite: Option<&str>, v: Value| {
        let mut w = v.clone();
        assert!(h.marken.herein(ICH, seite, &mut w).is_err(), "{v}");
    };
    nein(Some(&andere), gut.clone());
    nein(None, gut.clone());
    nein(Some("gibt-es-nicht"), gut.clone());
    for (nr, feld, wert) in [
        (0, "title", marke.clone()),
        (0, "customTemplate", json!(format!("x {m}"))),
        (1, "icalUrl", marke.clone()),
        (4, "url", marke.clone()),
        (4, "url", json!(format!("https://boese.example/?{m}"))),
        (5, "text", marke.clone()),
        (5, "content", json!(m.to_uppercase().to_lowercase())),
    ] {
        let mut v = gut.clone();
        v[nr]["properties"][feld] = wert;
        nein(Some(&id), v);
    }
    // Andere Art bei gleicher Kennung, Marke außerhalb der Einstellungen, als Schlüssel.
    let mut v = gut.clone();
    v[0]["type"] = json!("widget_news");
    nein(Some(&id), v);
    let mut v = gut.clone();
    v[0]["group_id"] = marke.clone();
    nein(Some(&id), v);
    let mut v = gut.clone();
    v[0]["properties"][m] = json!(1);
    nein(Some(&id), v);
    // Unter anderem Passwort und mit erfundener Marke.
    let mut v = gut.clone();
    assert_eq!(Marken::new().herein(ICH, Some(&id), &mut v), Err(Fehler::Unbekannt));
    let mut v = gut.clone();
    v[0]["properties"]["icalUrl"] = json!(format!("{VOR}{}", "0".repeat(72)));
    nein(Some(&id), v);
}

#[test]
fn a_hidden_address_shows_no_other_part_and_no_other_device() {
    let h = haus();
    let id = h.seite(kalender());
    let gut = h.unterwegs(&id, false)["elements"].clone();
    for (nr, feld, wert) in [(4, "jsonPath", "passwort"), (4, "jsonPath", ""), (3, "entityId", "sensor.anders")] {
        let mut v = gut.clone();
        v[nr]["properties"][feld] = json!(wert);
        assert_eq!(h.marken.herein(ICH, Some(&id), &mut v), Err(Fehler::NurZuhause), "{feld} {wert}");
    }
    let mut v = gut;
    v[4]["properties"] = json!({ "url": "https://a.example/x.json", "jsonPath": "b" });
    h.marken.herein(ICH, Some(&id), &mut v).unwrap();
}

#[test]
fn new_addresses_lead_to_the_internet_only() {
    let h = haus();
    for boese in ["http://192.168.1.1/", "http://nas.fritz.box/x", "https://[::1]/", "https://[2003:e0:1:2::1]/x.ics", "webcal://[2606:4700::1111]:8080/x.ics", "http://127.0.0.1:8080", "http://drucker/x", "http://10.0.0.1#von-unterwegs"] {
        let mut v = json!([el("n", "widget_news", json!({ "feedUrl": boese }))]);
        assert_eq!(h.marken.herein(ICH, None, &mut v), Err(Fehler::NurOeffentlich), "{boese}");
    }
}

#[test]
fn pages_with_a_wifi_code_stay_closed() {
    let h = haus();
    let wlan = json!([el("q", "widget_qr", json!({ "content": " WIFI:S:Netz;P:geheim;;" })), el("t", "text", json!({ "text": "geheim" }))]);
    let id = h.seite(wlan.clone());
    let v = h.unterwegs(&id, false);
    assert!(!v.to_string().contains("geheim"), "{v}");
    assert_eq!((&v["nur_zuhause"], &v["elements"]), (&json!(true), &json!([])));
    assert_eq!(h.marken.herein(ICH, Some(&id), &mut wlan.clone()), Err(Fehler::NurZuhause));
}

/// Jede Marke in `v` mit ihrem Platz.
fn marken_in(v: &Value, wo: String, da: &mut Vec<(String, String)>) {
    match v {
        Value::String(s) if s.starts_with(VOR) => da.push((wo, s.clone())),
        Value::Array(a) => a.iter().enumerate().for_each(|(i, v)| marken_in(v, format!("{wo}/{i}"), da)),
        Value::Object(m) => m.iter().for_each(|(k, v)| marken_in(v, format!("{wo}/{k}"), da)),
        _ => {}
    }
}

/// Fund 3: An Marken ist nicht abzulesen, ob zwei Werte gleich sind, auch nicht der geratene und der echte.
#[test]
fn marks_tell_nothing_about_their_value() {
    let h = haus();
    let ort = |id: &str, lat: f64, name: &str| el(id, "widget_calendar", json!({ "latitude": lat, "calendars": [{ "name": name }, { "name": name }] }));
    let id = h.seite(json!([ort("a", 52.123456, "Lena"), ort("b", 52.123456, "Lena"), ort("c", 1.0, "Ein sehr viel längerer Name als der andere")]));
    let (mut alle, mut laengen) = (Vec::new(), std::collections::HashSet::new());
    for _ in 0..3 {
        marken_in(&h.unterwegs(&id, false), String::new(), &mut alle);
    }
    // Geraten und gespeichert: Auch die Antwort darauf zeigt keine bekannte Marke.
    let mut v = json!({ "id": id, "elements": [ort("a", 52.123456, "Lena")] });
    h.marken.herein(ICH, Some(&id), &mut v["elements"]).unwrap();
    h.marken.hinaus(&mut v, Some(ICH));
    marken_in(&v, String::new(), &mut alle);
    assert_eq!(alle.len(), 3 * 9 + 3);
    // Sechs gleiche Zeichen in Folge am selben Platz sind bei Zufall unter 30 Marken so gut wie ausgeschlossen.
    let teile: std::collections::HashSet<String> = alle.iter().flat_map(|(_, m)| (0..6).map(move |i| format!("{i}{}", &m[VOR.len() + i * 12..][..12]))).collect();
    assert_eq!(teile.len(), alle.len() * 6, "Teile von Marken wiederholen sich");
    laengen.extend(alle.iter().map(|(_, m)| m.len()));
    assert_eq!(laengen.len(), 1, "die Länge verrät den Wert");
    // Und die Oberfläche erkennt sie.
    let js = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/js/core/marken.js")).unwrap();
    assert!(js.contains(&format!("/^{VOR}[0-9a-f]{{{}}}$/", alle[0].1.len() - VOR.len())), "marken.js kennt eine andere Länge");
}

/// Fund 3: Eine Marke gilt an genau einem Platz, für genau eine Person.
#[test]
fn a_mark_cannot_be_carried_anywhere() {
    let h = haus();
    let id = h.seite(kalender());
    let gut = h.unterwegs(&id, false)["elements"].clone();
    h.marken.herein(ICH, Some(&id), &mut gut.clone()).unwrap();
    for wer in ["mia", "", "anna "] {
        assert_eq!(h.marken.herein(wer, Some(&id), &mut gut.clone()), Err(Fehler::Unbekannt), "{wer:?}");
    }
    let mut alle = Vec::new();
    marken_in(&gut, String::new(), &mut alle);
    assert_eq!(alle.len(), 11);
    // Dasselbe Feld unter jeder Kennung und Seite, jede Marke auf jedem fremden Platz.
    for (von, m) in &alle {
        for (nach, _) in alle.iter().filter(|(n, _)| n != von) {
            let gleich = |p: &str| p.replace("/calendars/0/", "/k/").replace("/calendars/1/", "/k/").replace("properties/icalUrl", "properties/k/icalUrl");
            let mut v = gut.clone();
            *v.pointer_mut(nach).unwrap() = json!(m);
            let r = h.marken.herein(ICH, Some(&id), &mut v);
            // Nur die Kalender eines Elements dürfen untereinander tauschen.
            assert_eq!(r.is_ok(), gleich(von) == gleich(nach), "{von} -> {nach}");
        }
    }
    // Zwei Elemente gleicher Art auf einer Seite.
    let zwei = h.seite(json!([el("a", "widget_news", json!({ "feedUrl": "https://a.example/1" })), el("b", "widget_news", json!({ "feedUrl": "https://a.example/2" }))]));
    let mut v = h.unterwegs(&zwei, false)["elements"].clone();
    v[1]["properties"]["feedUrl"] = v[0]["properties"]["feedUrl"].clone();
    assert_eq!(h.marken.herein(ICH, Some(&zwei), &mut v), Err(Fehler::Unbekannt));
    // Mit einem Neustart gilt keine mehr, auch wenn die Nummern wieder von vorn zählen.
    let neu = Haus { marken: Marken::new(), store: h.store.clone(), dir: h.dir.join("x") };
    neu.unterwegs(&id, false);
    assert_eq!(neu.marken.herein(ICH, Some(&id), &mut gut.clone()), Err(Fehler::Unbekannt));
}

/// Fund 3: Adresse der einen und Teil der anderen Fassung zeigten Fremdes aus der Antwort.
#[test]
fn address_and_part_of_two_versions_do_not_mix() {
    let h = haus();
    let teil = |url: &str, pfad: &str| json!([el("c", "widget_custom", json!({ "url": url, "jsonPath": pfad }))]);
    let id = h.seite(teil("https://a.example/geheim", "a.temperatur"));
    let alt = h.unterwegs(&id, false)["elements"].clone();
    h.store.update_design(&id, DesignPatch { elements: Some(elemente(teil("https://b.example/geheim", "b.passwort"))), ..Default::default() }, jiff::Timestamp::now()).unwrap();
    let neu = h.unterwegs(&id, false)["elements"].clone();
    for (adresse, pfad, geht) in [(&alt, &alt, true), (&neu, &neu, true), (&alt, &neu, false), (&neu, &alt, false)] {
        let mut v = alt.clone();
        v[0]["properties"] = json!({ "url": adresse[0]["properties"]["url"], "jsonPath": pfad[0]["properties"]["jsonPath"] });
        assert_eq!(h.marken.herein(ICH, Some(&id), &mut v), if geht { Ok(()) } else { Err(Fehler::NurZuhause) });
    }
    // Der Teil in anderer Gestalt oder ganz weg.
    for pfad in [json!(["b.passwort"]), json!({ "a": 1 }), json!(null), json!(7), json!("b.passwort")] {
        let mut v = alt.clone();
        v[0]["properties"]["jsonPath"] = pfad;
        assert_eq!(h.marken.herein(ICH, Some(&id), &mut v), Err(Fehler::NurZuhause));
    }
}

/// Fund 3: Wer den Speicher füllt, verdrängt nur sich selbst.
#[test]
fn one_person_cannot_push_out_the_others() {
    let h = haus();
    let id = h.seite(kalender());
    let holen = |wer: &str| {
        let mut v = json!(*h.store.design(&id).unwrap());
        h.marken.hinaus(&mut v, Some(wer));
        v["elements"].clone()
    };
    let da: Vec<(String, Value)> = (0..19).map(|n| format!("person-{n}")).map(|p| (p.clone(), holen(&p))).collect();
    let flut = |n: usize| {
        let namen: Vec<Value> = (0..200).map(|i| json!({ "name": format!("{n}-{i}-{}", "x".repeat(4000)) })).collect();
        let mut v = json!({ "id": id, "elements": [el("k", "widget_calendar", json!({ "calendars": namen }))] });
        h.marken.hinaus(&mut v, Some("boese"));
    };
    for n in 0..20 {
        flut(n);
        let g = crate::auth::lock(&h.marken.gemerkt);
        let summe: usize = g.werte.values().map(|w| w.bytes).sum();
        assert!(summe <= PLATZ && summe == g.belegt.values().sum::<usize>() && g.nummern.len() == g.werte.len(), "{summe}");
    }
    for (wer, mut v) in da {
        assert_eq!(h.marken.herein(&wer, Some(&id), &mut v), Ok(()), "{wer}");
    }
    // Die Flut selbst sperrt niemanden aus, der danach kommt, auch nicht den, der sie auslöst.
    for wer in ["neu", "boese"] {
        assert_eq!(h.marken.herein(wer, Some(&id), &mut holen(wer)), Ok(()), "{wer}");
    }
}

/// Fund 3: Eine Stunde bearbeiten, 90 Vorschauen je Minute, 240-mal speichern, dabei andere Seiten ansehen.
#[test]
fn an_hour_of_editing_never_asks_for_a_reload() {
    let h = haus();
    let id = h.seite(kalender());
    let andere: Vec<String> = (0..60).map(|n| h.seite(json!([el("k", "widget_calendar", json!({ "icalUrl": format!("https://a.example/{n}/{}", "p".repeat(200)) }))]))).collect();
    let offen = h.unterwegs(&id, false)["elements"].clone();
    let mut entwurf = offen.clone();
    for n in 0..5400usize {
        // Getipptes ist in jeder Vorschau ein anderes.
        entwurf[0]["properties"]["title"] = json!(format!("Termine {n}"));
        entwurf[0]["properties"]["calendars"][1]["name"] = json!(format!("Name {n}"));
        h.marken.herein(ICH, Some(&id), &mut entwurf.clone()).unwrap_or_else(|e| panic!("Vorschau {n}: {e:?}"));
        if n % 22 == 0 {
            let mut v = json!({ "id": id, "elements": entwurf });
            h.marken.herein(ICH, Some(&id), &mut v["elements"]).unwrap_or_else(|e| panic!("Speichern {n}: {e:?}"));
            h.marken.hinaus(&mut v, Some(ICH));
            h.unterwegs(&andere[n / 22 % 60], false);
        }
    }
    // Auch „Rückgängig“ bis zum Anfang geht noch.
    h.marken.herein(ICH, Some(&id), &mut offen.clone()).unwrap();
}

/// Fund 3: Was gerade in Vorschauen steht, bleibt, auch wenn dieselbe Person den Speicher mehrfach füllt.
#[test]
fn a_page_in_use_outlives_what_nobody_uses() {
    let h = haus();
    let id = h.seite(kalender());
    let (offen, liegt) = (h.unterwegs(&id, false)["elements"].clone(), h.unterwegs(&h.seite(kalender()), false));
    for n in 0..600 {
        h.marken.herein(ICH, Some(&id), &mut offen.clone()).unwrap_or_else(|e| panic!("{n}: {e:?}"));
        let mut v = json!({ "id": "andere", "elements": [el("k", "widget_calendar", json!({ "icalUrl": format!("https://a.example/{n}/{}", "p".repeat(4000)) }))] });
        h.marken.hinaus(&mut v, Some(ICH));
    }
    // Gegenstück: Die ungenutzte Seite ist wirklich verdrängt, der Speicher war also voll.
    let andere = liegt["id"].as_str().unwrap();
    assert_eq!(h.marken.herein(ICH, Some(andere), &mut liegt["elements"].clone()), Err(Fehler::Unbekannt));
}
