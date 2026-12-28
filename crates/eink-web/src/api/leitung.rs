//! Fragen des Servers an den Rahmen selbst. Der Wächter in `away` lässt sie nur
//! durch die eigene Verbindung herein.

use eink_core::say;
use std::time::Duration;

use axum::extract::{Extension, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use eink_core::NetMode;
use eink_tunnel::link::{ist_anzeigename, Entscheidung, Ergebnis, Vorstellen};
use eink_tunnel::stand::{Stand, Zustand, GEDULD};
use serde::Deserialize;
use serde_json::json;
use tokio::time::{sleep, timeout, Instant};

use super::Ctx;
use crate::away::Via;
use crate::gaeste::{NeueEinladung, Rolle};
use crate::http::{blocking, ok, ApiError, ApiResult, Json};

/// So oft schaut der Rahmen während einer offenen Frage nach einem neuen Bild.
const TAKT: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
pub struct Nach {
    nach: Option<u64>,
}

async fn jetzt(ctx: &Ctx, vorraum: bool) -> Stand {
    let device = ctx.app.device.clone();
    let netz = blocking(move || device.status()).await.ok().and_then(Result::ok);
    // Verwaltet der Rahmen sein Netz nicht, kennt nur die Einstellung den gewählten Namen.
    let name = netz.map(|n| if n.mode == NetMode::Unmanaged { ctx.app.store.prefs().device_name } else { n.name });
    let bild = ctx.app.engine.shown().map(|f| f.hash().to_string()[..16].to_string());
    let zustand = if ctx.app.store.problems().is_empty() { Zustand::Gut } else { Zustand::Hinweis };
    let angebot = ctx.tuer.angebot(ctx.app.clock.mono());
    let clock = &ctx.app.clock;
    let diagnose_bis = ctx.gaeste.diagnose(clock.now(), clock.synced()).bis.filter(|_| !vorraum).and_then(|b| i64::try_from(b).ok());
    // Die Nummer folgt aus dem Inhalt: gleich, solange sich nichts ändert, auch über Neustarts.
    let kern = json!([name, bild, zustand, angebot.as_ref().map(|a| &a.pruefsumme), diagnose_bis]).to_string();
    let nr = u64::from_str_radix(&crate::auth::digest(&kern)[..13], 16).unwrap_or(1);
    Stand {
        nr,
        name: name.filter(|n| ist_anzeigename(n)).unwrap_or_else(|| "E-Ink Display".into()),
        bild,
        zustand,
        angebot,
        leben: None,
        diagnose_bis,
        wege: eink_tunnel::routen::WEGE,
    }
}

/// Bleibt offen, solange sich gegenüber `nach` nichts ändert.
pub async fn stand(State(ctx): State<Ctx>, Extension(via): Extension<Via>, Query(q): Query<Nach>) -> ApiResult {
    let bis = Instant::now() + Duration::from_secs(GEDULD);
    let mut neu = ctx.tuer.neu.subscribe();
    loop {
        let mut s = jetzt(&ctx, via.vorraum).await;
        // Zählt nicht zur Nummer: Morgen steht sonst nichts Neues darin.
        if !via.vorraum {
            s.leben = super::leben::faellig(&ctx).await;
        }
        if s.leben.is_some() || q.nach != Some(s.nr) || Instant::now() >= bis {
            return ok(&s);
        }
        tokio::select! {
            () = sleep(TAKT) => {}
            _ = neu.changed() => {}
        }
    }
}

pub async fn vorstellen(State(ctx): State<Ctx>, Extension(via): Extension<Via>, Json(v): Json<Vorstellen>) -> ApiResult {
    use crate::tuer::Antwort::{Sofort, Warten};
    let schluessel = ctx.app.zentrale.schluessel().ok_or_else(|| ApiError::missing(say!(de: "Hier richtet niemand etwas ein.", en: "Nobody is setting anything up here.")))?;
    let server = ctx.app.zentrale.status()?.server;
    let mut neu = ctx.tuer.neu.subscribe();
    let vorraum = via.vorraum;
    loop {
        let (c, v, schluessel, server) = (ctx.clone(), v.clone(), schluessel.clone(), server.clone());
        let antwort = blocking(move || {
            let clock = &c.app.clock;
            let einladung = || match vorraum {
                // Wer hier einlädt, gehört zu einem Haushalt, den der Server nicht mehr führt.
                true => Ok(Entscheidung { ergebnis: Ergebnis::Abgelaufen, sitzung: None, beleg: None }),
                false => c.gaeste.einloesen(&v, &schluessel, &server, clock.now(), clock.synced()),
            };
            c.tuer.vorstellen(&v, &schluessel, &server, clock.mono(), einladung)
        });
        match antwort.await?.map_err(ApiError::internal)? {
            Sofort(e) => return ok(&e),
            // Danach fragt die Schleife noch einmal: entschieden, ersetzt oder abgelaufen.
            Warten(rest) => {
                if timeout(rest, neu.changed()).await.is_err() {
                    return ok(&Entscheidung { ergebnis: Ergebnis::Abgelaufen, sitzung: None, beleg: None });
                }
            }
        }
    }
}

#[derive(Deserialize)]
pub struct Wer {
    person: String,
}

#[derive(Deserialize)]
pub struct NeueRolle {
    person: String,
    rolle: Rolle,
}

pub async fn entfernen(State(ctx): State<Ctx>, Json(w): Json<Wer>) -> ApiResult {
    let c = ctx.clone();
    let ok_ = blocking(move || c.gaeste.person_entfernen(&w.person)).await?.map_err(ApiError::internal)?;
    ok(&json!({ "ok": ok_ }))
}

pub async fn rolle(State(ctx): State<Ctx>, Json(w): Json<NeueRolle>) -> ApiResult {
    let c = ctx.clone();
    let ok_ = blocking(move || c.gaeste.rolle(&w.person, w.rolle)).await?.map_err(ApiError::internal)?;
    ok(&json!({ "ok": ok_ }))
}

fn sitzung(headers: &HeaderMap) -> String {
    headers.get(eink_tunnel::SITZUNG).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string()
}

/// Neues Handy oder neue Person, ohne dass zu Hause jemand zustimmt.
pub async fn einladen(State(ctx): State<Ctx>, headers: HeaderMap, Json(e): Json<NeueEinladung>) -> ApiResult {
    let token = sitzung(&headers);
    blocking(move || ctx.gaeste.einladen(&token, e, ctx.app.clock.now(), ctx.app.clock.synced())).await??;
    ok(&json!({ "ok": true }))
}

pub async fn ausladen(State(ctx): State<Ctx>, headers: HeaderMap, Path(nr): Path<String>) -> ApiResult {
    let token = sitzung(&headers);
    blocking(move || ctx.gaeste.ausladen(&token, &nr, ctx.app.clock.now())).await??;
    ok(&json!({ "ok": true }))
}

/// Nur solange zu Hause der Schalter an ist, und jeder Abruf ist dort zu sehen.
pub async fn diagnose(State(ctx): State<Ctx>) -> ApiResult {
    blocking(move || {
        let clock = &ctx.app.clock;
        if !ctx.gaeste.diagnose_geholt(clock.now(), clock.synced()).map_err(ApiError::internal)? {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "nicht_erlaubt", say!(de: "Die Diagnose ist am Rahmen ausgeschaltet.", en: "Diagnostics are switched off on the frame.")));
        }
        ok(&crate::diagnose::liste(&ctx))
    })
    .await?
}

pub async fn abmelden(State(ctx): State<Ctx>, headers: HeaderMap) -> ApiResult {
    let token = sitzung(&headers);
    let ok_ = blocking(move || ctx.gaeste.abmelden(&token)).await?.map_err(ApiError::internal)?;
    ok(&json!({ "ok": ok_ }))
}

/// Neuer Ausweis des Servers, unterschrieben mit dem Reserveschlüssel. Gilt ab
/// dem nächsten Verbinden, auch mit neuer Adresse.
pub async fn ausweis(State(ctx): State<Ctx>, Json(brief): Json<serde_json::Value>) -> ApiResult {
    blocking(move || ctx.app.zentrale.ausweis(&brief.to_string())).await??;
    ok(&json!({ "ok": true }))
}

/// Jemand hat den Rahmen im Portal abgegeben: alle vergessen, dann trennen.
pub async fn abschied(State(ctx): State<Ctx>) -> ApiResult {
    let c = ctx.clone();
    blocking(move || c.gaeste.alle_entfernen()).await?.map_err(ApiError::internal)?;
    ctx.tuer.schliessen();
    // Die Antwort nimmt noch den Weg, der gleich zugeht.
    tokio::spawn(async move {
        sleep(Duration::from_secs(1)).await;
        let zentrale = ctx.app.zentrale.clone();
        if let Ok(Err(e)) = blocking(move || zentrale.set(Some(false), None)).await {
            log::error!("Verbindung zum Server nicht ausgeschaltet: {}", e);
        }
    });
    ok(&json!({ "ok": true }))
}
