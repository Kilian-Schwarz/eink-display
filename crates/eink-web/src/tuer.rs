//! Der Einrichtungslink am Rahmen und die Rückfrage, wer ihn eingelöst hat.
//! Nur im Arbeitsspeicher: Ein Neustart macht jeden Link ungültig.

use std::io;
use std::sync::Mutex;
use std::time::Duration;

use eink_tunnel::link::{Beleg, Entscheidung, Ergebnis, Geheimnis, Seite, Vertrauen, Vorstellen, Vorstellung, Zusage, GILT};
use eink_tunnel::stand::{Angebot, Art};
use serde::Serialize;
use tokio::sync::watch;

use crate::auth::lock;

/// So lange antwortet der Rahmen auf denselben Beleg gleich, falls die Leitung
/// nach dem Ja abreißt.
pub const NACHHALL: Duration = Duration::from_secs(5 * 60);

struct Frage {
    nr: u64,
    beleg: Beleg,
    wer: Vorstellung,
}

struct Offen {
    art: Art,
    geheimnis: Geheimnis,
    pruefsumme: String,
    vertrauen: Vertrauen,
    /// `Clock::mono`.
    bis: Duration,
    frage: Option<Frage>,
}

struct Erledigt {
    pruefsumme: String,
    beleg: Beleg,
    antwort: Entscheidung,
    bis: Duration,
}

#[derive(Default)]
struct Inner {
    offen: Option<Offen>,
    erledigt: Vec<Erledigt>,
    nr: u64,
}

/// Was die Seite zu Hause vom offenen Link zeigt.
#[derive(Serialize)]
pub struct LinkZeile {
    pub adresse: String,
    pub art: Art,
    pub sekunden: u64,
}

#[derive(Serialize)]
pub struct FrageZeile {
    pub nr: u64,
    pub name: String,
    pub geraet: String,
    pub art: Art,
}

pub enum Antwort {
    Sofort(Entscheidung),
    /// Jemand muss zu Hause entscheiden, höchstens so lange.
    Warten(Duration),
}

pub struct Tuer {
    inner: Mutex<Inner>,
    /// Zählt jede Änderung am Angebot und jede Entscheidung.
    pub neu: watch::Sender<u64>,
}

fn nur(ergebnis: Ergebnis) -> Entscheidung {
    Entscheidung { ergebnis, sitzung: None, beleg: None }
}

impl Inner {
    fn aufraeumen(&mut self, now: Duration) {
        self.offen.take_if(|o| o.bis <= now);
        self.erledigt.retain(|e| e.bis > now);
    }
}

impl Tuer {
    pub fn new() -> Self {
        Tuer { inner: Mutex::default(), neu: watch::Sender::new(0) }
    }

    /// Eine offene Frage des Servers soll gleich noch einmal nachsehen.
    pub fn wecken(&self) {
        self.melden();
    }

    fn melden(&self) {
        self.neu.send_modify(|n| *n += 1);
    }

    /// Ein neuer Link ersetzt den alten, auch wenn dort gerade jemand wartet.
    pub fn oeffnen(&self, art: Art, schluessel: &str, now: Duration) -> io::Result<()> {
        let geheimnis = Geheimnis::neu()?;
        let mut i = lock(&self.inner);
        i.offen = Some(Offen {
            art,
            pruefsumme: geheimnis.karte().pruefsumme(),
            vertrauen: geheimnis.fuer_rahmen(schluessel),
            geheimnis,
            bis: now + Duration::from_secs(GILT.into()),
            frage: None,
        });
        drop(i);
        self.melden();
        Ok(())
    }

    pub fn schliessen(&self) {
        if lock(&self.inner).offen.take().is_some() {
            self.melden();
        }
    }

    /// Nach dem Einlösen ist der Link verbraucht und wird nicht mehr gezeigt.
    pub fn zeigen(&self, server: &str, now: Duration) -> (Option<LinkZeile>, Option<FrageZeile>) {
        let mut i = lock(&self.inner);
        i.aufraeumen(now);
        let Some(o) = &i.offen else { return (None, None) };
        match &o.frage {
            Some(f) => (None, Some(FrageZeile { nr: f.nr, name: f.wer.name.clone(), geraet: f.wer.geraet.clone(), art: o.art })),
            None => (Some(LinkZeile { adresse: o.geheimnis.adresse(server), art: o.art, sekunden: (o.bis - now).as_secs() }), None),
        }
    }

    pub fn angebot(&self, now: Duration) -> Option<Angebot> {
        let mut i = lock(&self.inner);
        i.aufraeumen(now);
        let o = i.offen.as_ref()?;
        let sekunden = u32::try_from((o.bis - now).as_secs()).unwrap_or(GILT).min(GILT);
        Some(Angebot { pruefsumme: o.pruefsumme.clone(), art: o.art, sekunden })
    }

    /// Der Server legt den Beleg eines Browsers vor, auch mehrmals denselben.
    /// Passt kein Link vom Rahmen, entscheidet `einladung`, unter derselben Sperre.
    pub fn vorstellen(
        &self,
        v: &Vorstellen,
        schluessel: &str,
        server: &str,
        now: Duration,
        einladung: impl FnOnce() -> io::Result<Entscheidung>,
    ) -> io::Result<Antwort> {
        let mut i = lock(&self.inner);
        i.aufraeumen(now);
        if let Some(e) = i.erledigt.iter().find(|e| e.pruefsumme == v.pruefsumme && e.beleg == v.beleg) {
            return Ok(Antwort::Sofort(e.antwort.clone()));
        }
        let nr = i.nr + 1;
        let Some(o) = i.offen.as_mut().filter(|o| o.pruefsumme == v.pruefsumme) else {
            let antwort = einladung()?;
            if antwort.ergebnis == Ergebnis::Ja {
                i.erledigt.push(Erledigt { pruefsumme: v.pruefsumme.clone(), beleg: v.beleg.clone(), antwort: antwort.clone(), bis: now + NACHHALL });
            }
            return Ok(Antwort::Sofort(antwort));
        };
        let rest = o.bis - now;
        match &o.frage {
            Some(f) if f.beleg == v.beleg => return Ok(Antwort::Warten(rest)),
            // Der Link gilt einmal.
            Some(_) => return Ok(Antwort::Sofort(nur(Ergebnis::Abgelaufen))),
            None => {}
        }
        let wer = o.vertrauen.pruefen(Seite::Browser, &v.beleg).then(|| serde_json::from_str::<Vorstellung>(&v.beleg.inhalt).ok()).flatten();
        let Some(wer) = wer.filter(|w| w.gueltig(schluessel, server)) else {
            return Ok(Antwort::Sofort(nur(Ergebnis::Falsch)));
        };
        o.frage = Some(Frage { nr, beleg: v.beleg.clone(), wer });
        i.nr = nr;
        Ok(Antwort::Warten(rest))
    }

    /// Ja oder Nein von zu Hause. `aufnehmen` legt bei Ja die Sitzung an.
    /// `Ok(None)`: Die Frage gibt es nicht mehr.
    pub fn entscheiden(
        &self,
        nr: u64,
        ja: bool,
        now: Duration,
        aufnehmen: impl FnOnce(Art, &Vorstellung) -> io::Result<String>,
    ) -> io::Result<Option<bool>> {
        let mut i = lock(&self.inner);
        i.aufraeumen(now);
        let Some(o) = i.offen.take_if(|o| o.frage.as_ref().is_some_and(|f| f.nr == nr)) else { return Ok(None) };
        let Some(f) = &o.frage else { return Ok(None) };
        let antwort = if ja {
            let sitzung = match aufnehmen(o.art, &f.wer) {
                Ok(s) => s,
                Err(e) => {
                    // Nicht gespeichert: Die Frage bleibt stehen.
                    i.offen = Some(o);
                    return Err(e);
                }
            };
            let zusage = Zusage { rahmen: f.wer.rahmen.clone(), person: f.wer.person.clone(), ergebnis: Ergebnis::Ja };
            let text = serde_json::to_string(&zusage)?;
            Entscheidung { ergebnis: Ergebnis::Ja, sitzung: Some(sitzung), beleg: Some(o.vertrauen.belegen(Seite::Rahmen, text)) }
        } else {
            nur(Ergebnis::Nein)
        };
        let beleg = f.beleg.clone();
        i.erledigt.push(Erledigt { pruefsumme: o.pruefsumme, beleg, antwort, bis: now + NACHHALL });
        drop(i);
        self.melden();
        Ok(Some(ja))
    }
}
