//! Der Einrichtungslink am Rahmen. Wer ihn einlöst, gehört dazu: Das Ja gab,
//! wer ihn zu Hause erzeugt hat. Er gilt einmal und höchstens eine Viertelstunde.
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

struct Offen {
    art: Art,
    geheimnis: Geheimnis,
    pruefsumme: String,
    vertrauen: Vertrauen,
    /// `Clock::mono`.
    bis: Duration,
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
}

/// Was die Seite zu Hause vom offenen Link zeigt.
#[derive(Serialize)]
pub struct LinkZeile {
    pub adresse: String,
    pub art: Art,
    pub sekunden: u64,
}

pub struct Tuer {
    inner: Mutex<Inner>,
    /// Zählt jede Änderung am Angebot und an den Proben.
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

    /// Ein neuer Link ersetzt den alten.
    pub fn oeffnen(&self, art: Art, schluessel: &str, now: Duration) -> io::Result<()> {
        let geheimnis = Geheimnis::neu()?;
        let mut i = lock(&self.inner);
        i.offen = Some(Offen {
            art,
            pruefsumme: geheimnis.karte().pruefsumme(),
            vertrauen: geheimnis.fuer_rahmen(schluessel),
            geheimnis,
            bis: now + Duration::from_secs(GILT.into()),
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
    pub fn zeigen(&self, server: &str, now: Duration) -> Option<LinkZeile> {
        let mut i = lock(&self.inner);
        i.aufraeumen(now);
        let o = i.offen.as_ref()?;
        Some(LinkZeile { adresse: o.geheimnis.adresse(server), art: o.art, sekunden: (o.bis - now).as_secs() })
    }

    pub fn angebot(&self, now: Duration) -> Option<Angebot> {
        let mut i = lock(&self.inner);
        i.aufraeumen(now);
        let o = i.offen.as_ref()?;
        let sekunden = u32::try_from((o.bis - now).as_secs()).unwrap_or(GILT).min(GILT);
        Some(Angebot { pruefsumme: o.pruefsumme.clone(), art: o.art, sekunden })
    }

    /// Der Server legt den Beleg eines Browsers vor, auch mehrmals denselben.
    /// `aufnehmen` legt die Sitzung an, `None` heißt: kein Platz. Passt kein Link
    /// vom Rahmen, entscheidet `einladung`. Beides unter der Sperre: Wer den Link
    /// schließt, ist danach sicher, dass niemand mehr darüber hereinkommt.
    pub fn vorstellen(
        &self,
        v: &Vorstellen,
        schluessel: &str,
        server: &str,
        now: Duration,
        aufnehmen: impl FnOnce(Art, &Vorstellung) -> io::Result<Option<String>>,
        einladung: impl FnOnce() -> io::Result<Entscheidung>,
    ) -> io::Result<Entscheidung> {
        let mut i = lock(&self.inner);
        i.aufraeumen(now);
        if let Some(e) = i.erledigt.iter().find(|e| e.pruefsumme == v.pruefsumme && e.beleg == v.beleg) {
            return Ok(e.antwort.clone());
        }
        let antwort = match i.offen.as_ref().filter(|o| o.pruefsumme == v.pruefsumme) {
            None => einladung()?,
            Some(o) => {
                let wer = o.vertrauen.pruefen(Seite::Browser, &v.beleg).then(|| serde_json::from_str::<Vorstellung>(&v.beleg.inhalt).ok()).flatten();
                // Ein falscher Beleg verbraucht den Link nicht.
                let Some(wer) = wer.filter(|w| w.gueltig(schluessel, server)) else { return Ok(nur(Ergebnis::Falsch)) };
                let Some(sitzung) = aufnehmen(o.art, &wer)? else { return Ok(nur(Ergebnis::Nein)) };
                let text = serde_json::to_string(&Zusage { rahmen: wer.rahmen, person: wer.person, ergebnis: Ergebnis::Ja })?;
                let beleg = o.vertrauen.belegen(Seite::Rahmen, text);
                i.offen = None;
                Entscheidung { ergebnis: Ergebnis::Ja, sitzung: Some(sitzung), beleg: Some(beleg) }
            }
        };
        if antwort.ergebnis == Ergebnis::Ja {
            i.erledigt.push(Erledigt { pruefsumme: v.pruefsumme.clone(), beleg: v.beleg.clone(), antwort: antwort.clone(), bis: now + NACHHALL });
            drop(i);
            self.melden();
        }
        Ok(antwort)
    }
}
