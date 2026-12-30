//! Wer den Rahmen von unterwegs benutzen darf: Personen und je Gerät eine
//! Sitzung. Eigene Datei, eigener Topf: Weder das Passwort noch eine Anmeldung
//! von zu Hause gilt unterwegs, und umgekehrt.

use eink_core::say;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use axum::http::StatusCode;
use eink_tunnel::link::{
    ist_anzeigename, Entscheidung, Ergebnis, Passkey, Seite, Vertrauen, Vorstellen, Vorstellung, Zusage, GILT_EINLADUNG,
};
use eink_tunnel::probe::{self, Anmelden, Angemeldet, Ausgang, Fehlt};
use eink_tunnel::stand::Art;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::auth::{digest, lock, new_token, seconds, write_secret};
use crate::http::{ApiError, ApiResult};
use crate::proben::Proben;

pub const FILE: &str = "unterwegs.json";
const DAY_S: u64 = 24 * 3600;
/// So lange gilt ein Gerät, das niemand benutzt.
const SESSION_S: u64 = 90 * DAY_S;
const RENEW_S: u64 = 7 * DAY_S;
/// Geräte je Person. Darüber fällt ihr ältestes weg, nie das eines anderen.
const JE_PERSON: usize = 6;
const MAX_PERSONS: usize = 20;
const MAX_EINLADUNGEN: usize = 10;
/// So lange bleibt die Diagnose nach dem Einschalten an.
const DIAGNOSE_S: u64 = 7 * DAY_S;

/// Wer mehr darf, steht weiter vorn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rolle {
    Besitzer,
    Mitglied,
    Gast,
}

#[derive(Clone, Serialize, Deserialize)]
struct Person {
    person: String,
    name: String,
    rolle: Rolle,
    #[serde(default)]
    passkeys: Vec<Passkey>,
    /// Mehr Rechte, die der Server für sie gemeldet hat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wunsch: Option<Wunsch>,
    /// Kam gerade dazu, und zu Hause hat das noch niemand gesehen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    neu: bool,
    /// Zuletzt über den Link vom Rahmen, nicht über eine Einladung.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    per_link: bool,
}

/// Gilt erst nach einem Ja zu Hause: Sonst machte ein übernommener Server jeden zum Besitzer.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Wunsch {
    rolle: Rolle,
    /// Schon abgelehnt. Der Server meldet Rollen bei jedem Verbinden neu, gefragt wird nur einmal.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    nein: bool,
}

/// `id` ist die Prüfsumme der Sitzung: Wer die Datei liest, kommt damit nicht hinein.
#[derive(Clone, Serialize, Deserialize)]
struct Sitzung {
    id: String,
    person: String,
    geraet: String,
    /// Sekunden seit 1970.
    expires: u64,
    /// Entstanden ohne bekannte Uhrzeit, bekommt ihre Frist später.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    undated: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Datei {
    version: u32,
    personen: Vec<Person>,
    /// Älteste zuerst.
    sitzungen: Vec<Sitzung>,
    /// „Nutzung des Displays sichern“ und die letzte Meldung.
    #[serde(default)]
    sichern: Sichern,
    #[serde(default)]
    einladungen: Vec<Einladung>,
    #[serde(default)]
    diagnose: Diagnose,
}

impl Datei {
    /// Was nur zusammen mit dem Haushalt gilt.
    fn haushalt_vergessen(&mut self) {
        (self.sichern, self.diagnose) = (Sichern::default(), Diagnose::default());
        self.einladungen.clear();
    }

    /// Neue Sitzung für jemanden aus `personen`. Mehr als `JE_PERSON` je Person
    /// gibt es nie, darum braucht es keine Grenze für alle zusammen.
    fn anmelden(&mut self, person: &str, geraet: &str, token: &str, now: u64, synced: bool) {
        self.sitzungen.retain(|s| s.undated || s.expires > now);
        let eigene = self.sitzungen.iter().filter(|s| s.person == person).count();
        let mut weg = (eigene + 1).saturating_sub(JE_PERSON);
        self.sitzungen.retain(|s| {
            let faellt = weg > 0 && s.person == person;
            weg -= usize::from(faellt);
            !faellt
        });
        self.sitzungen.push(Sitzung {
            id: digest(token),
            person: person.into(),
            geraet: geraet.into(),
            expires: now + SESSION_S,
            undated: !synced,
        });
    }

    /// Person hinter einer gültigen Sitzung.
    fn person(&self, id: &str, now: u64) -> Option<&Person> {
        let s = self.sitzungen.iter().find(|s| s.id == id && (s.undated || s.expires > now))?;
        self.personen.iter().find(|p| p.person == s.person)
    }
}

/// Wer sie einlöst, braucht kein Ja am Rahmen: Das hat vorab jemand gegeben,
/// der schon Zugang hat. Der Server kennt den Link nicht.
#[derive(Clone, Serialize, Deserialize)]
struct Einladung {
    /// Anfang der Prüfsumme des Links.
    nr: String,
    vertrauen: String,
    rolle: Rolle,
    /// Neues Gerät für genau diese Person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    person: Option<String>,
    /// Wer einlädt, und mit welcher Sitzung.
    von: String,
    sitzung: String,
    /// Sekunden seit 1970.
    bis: u64,
}

impl Einladung {
    /// Liegt das Ende zu weit weg, ging die Uhr damals vor.
    fn gilt(&self, now: u64) -> bool {
        self.bis > now && self.bis - now <= GILT_EINLADUNG.into()
    }
}

/// `POST /leitung/einladung`
#[derive(Deserialize)]
pub struct NeueEinladung {
    nr: String,
    vertrauen: String,
    rolle: Rolle,
    #[serde(default)]
    person: Option<String>,
    sekunden: u32,
}

/// „Diagnose erlauben“ und wann der Server sie zuletzt geholt hat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnose {
    /// Sekunden seit 1970.
    pub bis: Option<u64>,
    pub geholt: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sichern {
    pub an: bool,
    /// Sekunden seit 1970.
    pub gemeldet: Option<u64>,
}

impl Sichern {
    /// Ohne eigene Meldung hat der Server nichts zu antworten.
    pub fn gemeldet_mit_haken(&self) -> bool {
        self.an && self.gemeldet.is_some()
    }

    /// Liegt die letzte Meldung in der Zukunft, ging die Uhr damals vor.
    fn faellig(&self, now: u64) -> bool {
        self.an && self.gemeldet.is_none_or(|g| now.abs_diff(g) >= DAY_S)
    }
}

#[derive(Serialize)]
pub struct GeraetZeile {
    pub id: String,
    pub geraet: String,
}

/// Für die Liste zu Hause.
#[derive(Serialize)]
pub struct PersonZeile {
    pub person: String,
    pub name: String,
    pub rolle: Rolle,
    /// Soll mehr dürfen und wartet auf ein Ja.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wunsch: Option<Rolle>,
    pub neu: bool,
    pub per_link: bool,
    pub geraete: Vec<GeraetZeile>,
}

pub struct Gaeste {
    path: PathBuf,
    live: Mutex<Datei>,
    /// Wer etwas entzieht, verwirft die Proben noch unter der Sperre von `live`;
    /// `passkey` prüft und legt an unter derselben. So gewinnt das Entziehen immer.
    proben: Mutex<Proben>,
    /// Der Server lässt über den Link niemand Neues herein, nur mit einer Einladung. Sagt er bei jedem Verbinden.
    nur_einladung: std::sync::atomic::AtomicBool,
}

/// Kürzel eines Geräts für die Oberfläche.
fn kurz(id: &str) -> &str {
    id.get(..16).unwrap_or(id)
}

impl Gaeste {
    pub fn new(dir: &Path) -> Self {
        let path = dir.join(FILE);
        let live = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Datei>(&b).ok())
            .filter(|d| d.version == 1)
            .unwrap_or_default();
        Gaeste { path, live: Mutex::new(live), proben: Mutex::default(), nur_einladung: Default::default() }
    }

    /// Erst auf der Karte, dann gültig: Ein Entfernen, das nicht gespeichert
    /// ist, käme nach dem nächsten Start zurück.
    fn change<T>(&self, f: impl FnOnce(&mut Datei) -> T) -> io::Result<T> {
        let mut live = lock(&self.live);
        let mut new = live.clone();
        new.version = 1;
        let out = f(&mut new);
        write_secret(&self.path, &new)?;
        *live = new;
        Ok(out)
    }

    /// Für den Stand. `None` nur, wenn der Zufall fehlt.
    pub fn probe(&self, mono: Duration) -> Option<String> {
        lock(&self.proben).zeigen(mono).ok()
    }

    /// Keine Unterschrift von vorher gilt mehr.
    pub fn proben_verwerfen(&self) {
        let _live = lock(&self.live);
        lock(&self.proben).verwerfen();
    }

    /// Anmeldung mit dem Passkey. Der Rahmen prüft selbst: Person und Passkey aus
    /// der eigenen Liste, die Unterschrift, eine eigene Probe darin, und nur einmal.
    /// `mit`: Rahmensitzung, die der Browser schon hat.
    #[allow(clippy::too_many_arguments)]
    pub fn passkey(&self, a: &Anmelden, mit: &str, schluessel: &str, server: &str, now: Timestamp, synced: bool, mono: Duration) -> io::Result<Angemeldet> {
        let nur = |ausgang| Ok(Angemeldet { ausgang, sitzung: None });
        let now = seconds(now);
        let mut live = lock(&self.live);
        let Some(p) = live.personen.iter().find(|p| p.person == a.person) else { return nur(Ausgang::PersonUnbekannt) };
        let Some(passkey) = p.passkeys.iter().find(|k| k.id == a.unterschrift.id) else { return nur(Ausgang::PasskeyUnbekannt) };
        let mut proben = lock(&self.proben);
        let aufgabe = match probe::pruefen(&a.unterschrift, &a.weg, passkey, schluessel, server, proben.gueltige(mono)) {
            Ok(aufgabe) => aufgabe,
            Err(Fehlt::Falsch) => return nur(Ausgang::Falsch),
            Err(Fehlt::Veraltet) => return nur(Ausgang::Veraltet),
        };
        if proben.benutzt(&aufgabe) {
            return nur(Ausgang::Veraltet);
        }
        if !ist_anzeigename(&a.geraet) {
            return nur(Ausgang::Falsch);
        }
        let token = if live.person(&digest(mit), now).is_some_and(|p| p.person == a.person) {
            mit.to_string()
        } else {
            let token = new_token()?;
            let mut new = live.clone();
            new.version = 1;
            new.anmelden(&a.person, &a.geraet, &token, now, synced);
            write_secret(&self.path, &new)?;
            *live = new;
            token
        };
        proben.verbrauchen(aufgabe, mono);
        Ok(Angemeldet { ausgang: Ausgang::Ja, sitzung: Some(token) })
    }

    /// Alle Passkeys der Person hinter der Sitzung `token`. Einen bekannten
    /// Schlüssel tauscht niemand aus. `None`: Die Sitzung gilt nicht.
    pub fn nachreichen(&self, token: &str, neue: Vec<Passkey>, now: Timestamp) -> ApiResult<Option<()>> {
        let mut live = lock(&self.live);
        let Some(p) = live.person(&digest(token), seconds(now)) else { return Ok(None) };
        let person = p.person.clone();
        // Dieselben Regeln wie beim Verbinden.
        let form = Vorstellung { rahmen: String::new(), ursprung: "https://".into(), person: person.clone(), name: "x".into(), geraet: "x".into(), passkeys: neue };
        let gut = !form.passkeys.is_empty() && form.gueltig("", "");
        let neue = form.passkeys;
        let doppelt = neue.iter().enumerate().any(|(i, k)| neue[..i].iter().any(|v| v.id == k.id));
        let fremd = live.personen.iter().filter(|p| p.person != person).any(|p| p.passkeys.iter().any(|k| neue.iter().any(|n| n.id == k.id)));
        if !gut || doppelt || fremd {
            return Err(ApiError::invalid(say!(de: "Diese Liste stimmt nicht.", en: "This list is not right.")));
        }
        let liste: Vec<Passkey> = neue.into_iter().map(|n| p.passkeys.iter().find(|k| k.id == n.id).cloned().unwrap_or(n)).collect();
        // Nur eine andere Reihenfolge ist kein Grund zu schreiben.
        if liste.len() == p.passkeys.len() && liste.iter().all(|k| p.passkeys.contains(k)) {
            return Ok(Some(()));
        }
        let mut new = live.clone();
        new.personen.iter_mut().filter(|p| p.person == person).for_each(|p| p.passkeys = liste.clone());
        write_secret(&self.path, &new).map_err(ApiError::internal)?;
        *live = new;
        Ok(Some(()))
    }

    /// Über den Link vom Rahmen. `Neu` entfernt alle, die vorher Zugang hatten.
    /// `None`: kein Platz für jemand Neues.
    pub fn aufnehmen(&self, art: Art, v: &Vorstellung, now: Timestamp, synced: bool) -> io::Result<Option<String>> {
        let token = new_token()?;
        let now = seconds(now);
        let mut live = lock(&self.live);
        let mut new = live.clone();
        new.version = 1;
        if art == Art::Neu {
            lock(&self.proben).verwerfen();
            (new.personen, new.sitzungen) = (Vec::new(), Vec::new());
            new.haushalt_vergessen();
        }
        let voll = new.personen.len() >= MAX_PERSONS;
        match new.personen.iter_mut().find(|p| p.person == v.person) {
            Some(p) => {
                (p.name, p.passkeys) = (v.name.clone(), v.passkeys.clone());
                // Eine Einladung, die noch niemand gesehen hat, bleibt als solche stehen.
                (p.per_link, p.neu) = (p.per_link || !p.neu, true);
            }
            None if voll => return Ok(None),
            None => new.personen.push(Person {
                person: v.person.clone(),
                name: v.name.clone(),
                rolle: if art == Art::Neu { Rolle::Besitzer } else { Rolle::Mitglied },
                passkeys: v.passkeys.clone(),
                wunsch: None,
                neu: true,
                per_link: true,
            }),
        }
        new.anmelden(&v.person, &v.geraet, &token, now, synced);
        write_secret(&self.path, &new)?;
        *live = new;
        Ok(Some(token))
    }

    /// Lädt mit der Sitzung `token` ein: jemand Neues nur als Besitzer, ein
    /// weiteres eigenes Gerät jeder.
    pub fn einladen(&self, token: &str, e: NeueEinladung, now: Timestamp, synced: bool) -> ApiResult<()> {
        let nein = |status, code: &str, text: eink_core::Say| Err(ApiError::new(status, code, text));
        if !synced {
            return nein(StatusCode::CONFLICT, "no_time", say!(de: "Der Rahmen kennt die Uhrzeit noch nicht. Versuche es gleich noch einmal.", en: "The frame doesn’t know the time yet. Try again in a moment."));
        }
        let (now, sitzung) = (seconds(now), digest(token));
        let nr = e.nr.len() == 16 && e.nr.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !nr || Vertrauen::lesen(&e.vertrauen).is_none() || !(1..=GILT_EINLADUNG).contains(&e.sekunden) {
            return Err(ApiError::invalid(say!(de: "Diese Einladung ist unvollständig.", en: "This invitation is incomplete.")));
        }
        // Prüfen und Merken unter einer Sperre: Wer gerade entfernt wird, lädt nicht mehr ein.
        let mut live = lock(&self.live);
        let Some(von) = live.person(&sitzung, now) else {
            return nein(StatusCode::UNAUTHORIZED, "kennt_dich_nicht", say!(de: "Der Rahmen kennt dieses Gerät nicht.", en: "The frame doesn’t know this device."));
        };
        let erlaubt = match &e.person {
            Some(p) => *p == von.person,
            None => von.rolle == Rolle::Besitzer && e.rolle != Rolle::Besitzer,
        };
        if !erlaubt {
            return nein(StatusCode::FORBIDDEN, "nicht_erlaubt", say!(de: "So darf dieses Gerät niemanden einladen.", en: "This device can’t invite anyone this way."));
        }
        let (von, rolle) = (von.person.clone(), if e.person.is_some() { von.rolle } else { e.rolle });
        let mut new = live.clone();
        new.einladungen.retain(|a| a.gilt(now) && !(a.nr == e.nr && a.von == von));
        if new.einladungen.len() >= MAX_EINLADUNGEN || new.einladungen.iter().any(|a| a.nr == e.nr) {
            return nein(StatusCode::CONFLICT, "zu_viele", say!(de: "Es sind schon zu viele Einladungen offen.", en: "There are already too many open invitations."));
        }
        let bis = now + u64::from(e.sekunden);
        new.einladungen.push(Einladung { nr: e.nr, vertrauen: e.vertrauen, rolle, person: e.person, von, sitzung, bis });
        write_secret(&self.path, &new).map_err(ApiError::internal)?;
        *live = new;
        Ok(())
    }

    /// Zieht eine Einladung zurück: wer sie ausgesprochen hat oder ein Besitzer.
    pub fn ausladen(&self, token: &str, nr: &str, now: Timestamp) -> ApiResult<()> {
        let now = seconds(now);
        let mut live = lock(&self.live);
        let Some(wer) = live.person(&digest(token), now) else {
            return Err(ApiError::new(StatusCode::UNAUTHORIZED, "kennt_dich_nicht", say!(de: "Der Rahmen kennt dieses Gerät nicht.", en: "The frame doesn’t know this device.")));
        };
        let meine = |e: &Einladung| e.nr == nr && (e.von == wer.person || wer.rolle == Rolle::Besitzer);
        if !live.einladungen.iter().any(|e| meine(e) && e.gilt(now)) {
            return Err(ApiError::missing(say!(de: "Diese Einladung gibt es nicht.", en: "This invitation doesn’t exist.")));
        }
        let mut new = live.clone();
        new.einladungen.retain(|e| !meine(e));
        write_secret(&self.path, &new).map_err(ApiError::internal)?;
        *live = new;
        Ok(())
    }

    /// Löst eine Einladung ein. Sie gilt einmal; ein falscher Beleg verbraucht sie nicht.
    pub fn einloesen(&self, v: &Vorstellen, schluessel: &str, server: &str, now: Timestamp, synced: bool) -> io::Result<Entscheidung> {
        let nur = |ergebnis| Ok(Entscheidung { ergebnis, sitzung: None, beleg: None });
        let now = seconds(now);
        let mut live = lock(&self.live);
        let nr = v.pruefsumme.get(..16).filter(|_| v.pruefsumme.len() == 64);
        let da = live.einladungen.iter().position(|e| synced && Some(e.nr.as_str()) == nr && e.gilt(now));
        let Some(da) = da else { return nur(Ergebnis::Abgelaufen) };
        let mut new = live.clone();
        let e = new.einladungen.remove(da);
        let Some(vertrauen) = Vertrauen::lesen(&e.vertrauen) else { return nur(Ergebnis::Falsch) };
        let wer = vertrauen.pruefen(Seite::Browser, &v.beleg).then(|| serde_json::from_str::<Vorstellung>(&v.beleg.inhalt).ok()).flatten();
        let Some(wer) = wer.filter(|w| w.gueltig(schluessel, server)) else { return nur(Ergebnis::Falsch) };
        let voll = new.personen.len() >= MAX_PERSONS;
        let bekannt = new.personen.iter_mut().find(|p| p.person == wer.person);
        match (&e.person, bekannt) {
            // Weiteres Gerät: nur für diese Person, ihre Rolle bleibt.
            (Some(p), Some(b)) if *p == b.person => (b.name, b.passkeys) = (wer.name.clone(), wer.passkeys.clone()),
            (Some(_), _) => return nur(Ergebnis::Falsch),
            // Sonst gäbe sich ein Gast als jemand aus, der mehr darf. `Rolle` beginnt beim Besitzer.
            (None, Some(b)) if b.rolle < e.rolle => return nur(Ergebnis::Falsch),
            (None, Some(b)) => (b.name, b.passkeys, b.rolle, b.wunsch) = (wer.name.clone(), wer.passkeys.clone(), e.rolle, None),
            (None, None) if voll => return nur(Ergebnis::Nein),
            (None, None) => new.personen.push(Person { person: wer.person.clone(), name: wer.name.clone(), rolle: e.rolle, passkeys: wer.passkeys.clone(), wunsch: None, neu: true, per_link: false }),
        }
        let token = new_token()?;
        new.anmelden(&wer.person, &wer.geraet, &token, now, synced);
        let zusage = Zusage { rahmen: wer.rahmen, person: wer.person, ergebnis: Ergebnis::Ja };
        let beleg = vertrauen.belegen(Seite::Rahmen, serde_json::to_string(&zusage)?);
        write_secret(&self.path, &new)?;
        *live = new;
        Ok(Entscheidung { ergebnis: Ergebnis::Ja, sitzung: Some(token), beleg: Some(beleg) })
    }

    /// Kennung und Rolle der Person hinter einer Sitzung. Verlängert sie wie zu Hause bei
    /// Gebrauch, höchstens einmal je Woche und nur mit bekannter Uhrzeit.
    pub fn person(&self, token: &str, now: Timestamp, synced: bool) -> Option<(String, Rolle)> {
        let now = seconds(now);
        let id = digest(token);
        let mut live = lock(&self.live);
        let s = live.sitzungen.iter().position(|s| s.id == id && (s.undated || s.expires > now))?;
        let wer = {
            let person = &live.sitzungen[s].person;
            live.personen.iter().find(|p| &p.person == person).map(|p| (p.person.clone(), p.rolle))?
        };
        let sitzung = &mut live.sitzungen[s];
        let due = now + SESSION_S >= sitzung.expires + RENEW_S || sitzung.expires > now + SESSION_S + RENEW_S;
        if synced && (due || sitzung.undated) {
            (sitzung.expires, sitzung.undated) = (now + SESSION_S, false);
            if let Err(e) = write_secret(&self.path, &*live) {
                log::warn!("{FILE} nicht gespeichert: {e}");
            }
        }
        Some(wer)
    }

    pub fn nur_einladung(&self) -> bool {
        self.nur_einladung.load(std::sync::atomic::Ordering::Relaxed) && !self.leer()
    }

    pub fn nur_einladung_setzen(&self, ja: bool) {
        self.nur_einladung.store(ja, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn personen(&self) -> Vec<PersonZeile> {
        let live = lock(&self.live);
        let geraete = |person: &str| {
            let own = live.sitzungen.iter().filter(|s| s.person == person);
            own.map(|s| GeraetZeile { id: kurz(&s.id).into(), geraet: s.geraet.clone() }).collect()
        };
        let row = |p: &Person| PersonZeile { person: p.person.clone(), name: p.name.clone(), rolle: p.rolle, wunsch: p.wunsch.filter(|w| !w.nein).map(|w| w.rolle), neu: p.neu, per_link: p.per_link, geraete: geraete(&p.person) };
        live.personen.iter().map(row).collect()
    }

    pub fn leer(&self) -> bool {
        lock(&self.live).personen.is_empty()
    }

    /// `false`: gab es nicht. Mehrfach unschädlich.
    pub fn person_entfernen(&self, person: &str) -> io::Result<bool> {
        if !lock(&self.live).personen.iter().any(|p| p.person == person) {
            return Ok(false);
        }
        self.change(|d| {
            lock(&self.proben).verwerfen();
            d.personen.retain(|p| p.person != person);
            d.sitzungen.retain(|s| s.person != person);
            d.einladungen.retain(|e| e.von != person);
            if d.personen.is_empty() {
                d.haushalt_vergessen();
            }
        })?;
        Ok(true)
    }

    /// Auch Einladungen von diesem Gerät: Ein verlorenes Handy könnte sich sonst
    /// vorher selbst eine ausgestellt haben.
    pub fn geraet_entfernen(&self, id: &str) -> io::Result<bool> {
        // Auch ohne diese Sitzung: Eine Unterschrift von dort könnte noch unterwegs sein.
        self.proben_verwerfen();
        if !lock(&self.live).sitzungen.iter().any(|s| kurz(&s.id) == id) {
            return Ok(false);
        }
        self.change(|d| {
            lock(&self.proben).verwerfen();
            d.sitzungen.retain(|s| kurz(&s.id) != id);
            d.einladungen.retain(|e| kurz(&e.sitzung) != id);
        })?;
        Ok(true)
    }

    /// Wer sich selbst abmeldet, etwa nach dem Wechsel aufs neue Handy, behält seine Einladungen.
    pub fn abmelden(&self, token: &str) -> io::Result<bool> {
        let id = digest(token);
        self.proben_verwerfen();
        if !lock(&self.live).sitzungen.iter().any(|s| s.id == id) {
            return Ok(false);
        }
        self.change(|d| {
            lock(&self.proben).verwerfen();
            d.sitzungen.retain(|s| s.id != id);
        })?;
        Ok(true)
    }

    /// Was der Server meldet. Weniger Rechte gelten sofort, mehr erst nach [`Gaeste::wunsch`].
    pub fn rolle(&self, person: &str, rolle: Rolle) -> io::Result<bool> {
        let Some((jetzt, wunsch)) = lock(&self.live).personen.iter().find(|p| p.person == person).map(|p| (p.rolle, p.wunsch)) else { return Ok(false) };
        // `Rolle` beginnt beim Besitzer.
        if rolle < jetzt {
            if wunsch.is_none_or(|w| w.rolle != rolle) {
                self.change(|d| d.personen.iter_mut().filter(|p| p.person == person).for_each(|p| p.wunsch = Some(Wunsch { rolle, nein: false })))?;
            }
        } else if rolle != jetzt || wunsch.is_some() {
            self.change(|d| {
                if rolle > jetzt {
                    lock(&self.proben).verwerfen();
                }
                d.personen.iter_mut().filter(|p| p.person == person).for_each(|p| (p.rolle, p.wunsch) = (p.rolle.max(rolle), None));
                // Andere einladen darf nur, wer Besitzer ist. Das eigene neue Gerät bleibt.
                d.einladungen.retain(|e| e.von != person || e.person.is_some() || rolle == Rolle::Besitzer);
            })?;
        }
        Ok(true)
    }

    /// Zu Hause hat jemand die neue Person gesehen. Mehrfach unschädlich.
    pub fn gesehen(&self, person: &str) -> io::Result<()> {
        if !lock(&self.live).personen.iter().any(|p| p.person == person && p.neu) {
            return Ok(());
        }
        self.change(|d| d.personen.iter_mut().filter(|p| p.person == person).for_each(|p| (p.neu, p.per_link) = (false, false)))
    }

    /// Ja oder Nein zu Hause. `rolle`: was dort stand; inzwischen anderes gilt nicht. `false`: vorbei.
    pub fn wunsch(&self, person: &str, rolle: Rolle, ja: bool) -> io::Result<bool> {
        let offen = Some(Wunsch { rolle, nein: false });
        self.change(|d| {
            let Some(p) = d.personen.iter_mut().find(|p| p.person == person && p.wunsch == offen) else { return false };
            if ja {
                (p.rolle, p.wunsch) = (rolle, None);
            } else {
                p.wunsch = Some(Wunsch { rolle, nein: true });
            }
            true
        })
    }

    pub fn alle_entfernen(&self) -> io::Result<()> {
        {
            let d = lock(&self.live);
            lock(&self.proben).verwerfen();
            let leer = d.personen.is_empty() && d.sitzungen.is_empty() && d.einladungen.is_empty();
            if leer && d.sichern == Sichern::default() && d.diagnose == Diagnose::default() {
                return Ok(());
            }
        }
        self.change(|d| {
            lock(&self.proben).verwerfen();
            (d.personen, d.sitzungen) = (Vec::new(), Vec::new());
            d.haushalt_vergessen();
        })
    }

    /// `bis` nur, solange sie wirklich an ist. Ohne Uhrzeit ist sie aus.
    pub fn diagnose(&self, now: Timestamp, synced: bool) -> Diagnose {
        let (d, now) = (lock(&self.live).diagnose, seconds(now));
        Diagnose { bis: d.bis.filter(|b| synced && *b > now && b - now <= DIAGNOSE_S), ..d }
    }

    /// Wann zuletzt abgerufen wurde, bleibt auch nach dem Ausschalten zu sehen.
    pub fn diagnose_setzen(&self, an: bool, now: Timestamp) -> io::Result<()> {
        if !an && lock(&self.live).diagnose.bis.is_none() {
            return Ok(());
        }
        self.change(|d| d.diagnose.bis = an.then(|| seconds(now) + DIAGNOSE_S))
    }

    /// Merkt einen Abruf. `false`: nicht erlaubt. Schont die Karte: höchstens
    /// einmal je Minute.
    pub fn diagnose_geholt(&self, now: Timestamp, synced: bool) -> io::Result<bool> {
        let d = self.diagnose(now, synced);
        let now = seconds(now);
        if d.bis.is_none() {
            return Ok(false);
        }
        if d.geholt.is_none_or(|g| now.abs_diff(g) >= 60) {
            self.change(|d| d.diagnose.geholt = Some(now))?;
        }
        Ok(true)
    }

    pub fn sichern(&self) -> Sichern {
        lock(&self.live).sichern
    }

    /// Aus vergisst auch, wann zuletzt gemeldet wurde.
    pub fn sichern_setzen(&self, an: bool) -> io::Result<()> {
        if self.sichern().an == an {
            return Ok(());
        }
        self.change(|d| d.sichern = Sichern { an, gemeldet: None })
    }

    pub fn meldung_faellig(&self, now: Timestamp) -> bool {
        self.sichern().faellig(seconds(now))
    }

    /// `true`: Jetzt melden. Prüfen und Merken unter einer Sperre, damit zwei
    /// Fragen zugleich nur eine Meldung ergeben.
    pub fn melden(&self, now: Timestamp) -> io::Result<bool> {
        let now = seconds(now);
        let mut live = lock(&self.live);
        if !live.sichern.faellig(now) {
            return Ok(false);
        }
        let mut new = live.clone();
        new.sichern.gemeldet = Some(now);
        write_secret(&self.path, &new)?;
        *live = new;
        Ok(true)
    }
}
