//! Fragen des Servers an den Rahmen selbst. Der Wächter in `away` lässt sie nur
//! durch die eigene Verbindung herein.

use eink_core::say;
use std::io;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::IntoResponse;
use eink_core::NetMode;
use eink_tunnel::link::{ist_anzeigename, Entscheidung, Ergebnis, Vorstellen, Vorstellung};
use eink_tunnel::probe::{Anmelden, Ausgang, Nachreichen};
use eink_tunnel::stand::{Stand, Zustand, GEDULD};
use serde::Deserialize;
use serde_json::json;
use tokio::time::{sleep, Instant};

use super::Ctx;
use crate::away::{answer_away, Via, Wieder};
use crate::gaeste::{NeueEinladung, Rolle};
use crate::http::{blocking, ok, ApiError, ApiResult, Json};
use crate::tuer::NACHHALL;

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
    // Zählt nicht zur Nummer: Es wechselt nur mit einem Neustart, und danach fragt der Server von vorn.
    let direkt = if ctx.direkt.is_some() && !vorraum { eink_tunnel::direkt::FASSUNG } else { 0 };
    let zeigen = !ctx.app.store.prefs().nearby_hidden;
    let finden = if direkt != 0 && zeigen { eink_tunnel::direkt::FINDEN } else { 0 };
    let probe = ctx.gaeste.probe(clock.mono());
    // Die Nummer folgt aus dem Inhalt: gleich, solange sich nichts ändert.
    let kern = json!([name, bild, zustand, angebot.as_ref().map(|a| &a.pruefsumme), diagnose_bis, probe, zeigen]).to_string();
    let nr = u64::from_str_radix(&crate::auth::digest(&kern)[..13], 16).unwrap_or(1);
    Stand {
        nr,
        name: name.filter(|n| ist_anzeigename(n)).unwrap_or_else(|| "Paper Pictures".into()),
        bild,
        zustand,
        angebot,
        leben: None,
        diagnose_bis,
        wege: eink_tunnel::routen::WEGE,
        probe,
        direkt,
        finden,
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
    let schluessel = ctx.app.zentrale.schluessel().ok_or_else(|| ApiError::missing(say!(de: "Hier richtet niemand etwas ein.", en: "Nobody is setting anything up here.")))?;
    blocking(move || {
        let server = ctx.app.zentrale.status()?.server;
        let clock = &ctx.app.clock;
        let aufnehmen = |art, wer: &Vorstellung| {
            let sitzung = ctx.gaeste.aufnehmen(art, wer, clock.now(), clock.synced())?;
            if sitzung.is_some() {
                // Noch unter der Sperre: Ein Ausschalten von zu Hause kommt sicher davor oder danach.
                let zentrale = &ctx.app.zentrale;
                // Bis der Server den Rahmen eingetragen hat, darf er noch in den Vorraum.
                zentrale.neuer_schluessel_gilt().and_then(|()| zentrale.einrichten(NACHHALL.as_secs() as u32)).map_err(|e| io::Error::other(e.code))?;
            }
            Ok(sitzung)
        };
        let einladung = || match via.vorraum {
            // Wer hier einlädt, gehört zu einem Haushalt, den der Server nicht mehr führt.
            true => Ok(Entscheidung { ergebnis: Ergebnis::Abgelaufen, sitzung: None, beleg: None }),
            false => ctx.gaeste.einloesen(&v, &schluessel, &server, clock.now(), clock.synced()),
        };
        ok(&ctx.tuer.vorstellen(&v, &schluessel, &server, clock.mono(), aufnehmen, einladung).map_err(ApiError::internal)?)
    })
    .await?
}

/// Anmeldung mit dem Passkey, geprüft wird sie hier noch einmal ganz.
pub async fn anmelden(State(ctx): State<Ctx>, Extension(via): Extension<Via>, headers: HeaderMap, Json(a): Json<Anmelden>) -> ApiResult {
    let mit = sitzung(&headers);
    let schluessel = ctx.app.zentrale.schluessel().ok_or_else(|| ApiError::internal("no key"))?;
    blocking(move || {
        let clock = &ctx.app.clock;
        // Angewählt ist nur der Name. Den Anschluss, den der Browser in der Herkunft nennt, kennt die Einstellung.
        let gewaehlt = ctx.app.zentrale.status()?.server;
        // Während des Umzugs steht die Leitung vielleicht noch unter dem früheren Namen.
        let derselbe = eink_tunnel::server::namen(&gewaehlt).iter().any(|n| n.split(':').next() == Some(&via.host));
        let server = if derselbe { &gewaehlt } else { &via.host };
        let r = ctx.gaeste.passkey(&a, &mit, &schluessel, server, clock.now(), clock.synced(), clock.mono()).map_err(ApiError::internal)?;
        if r.ausgang == Ausgang::Ja {
            // Der Server soll die nächste Probe gleich bekommen.
            ctx.tuer.wecken();
        }
        ok(&r)
    })
    .await?
}

/// Alle Passkeys der Person, die gerade zugreift.
pub async fn passkeys(State(ctx): State<Ctx>, headers: HeaderMap, Json(n): Json<Nachreichen>) -> ApiResult {
    let token = sitzung(&headers);
    blocking(move || match ctx.gaeste.nachreichen(&token, n.passkeys, ctx.app.clock.now())? {
        Some(()) => ok(&json!({ "ok": true })),
        None => Err(ApiError::new(StatusCode::UNAUTHORIZED, "kennt_dich_nicht", say!(de: "Der Rahmen kennt dieses Gerät nicht.", en: "The frame doesn’t know this device."))),
    })
    .await?
}

#[derive(Deserialize)]
pub struct Wer {
    person: String,
}

#[derive(Deserialize)]
pub struct NeueRolle {
    person: String,
    rolle: Rolle,
    /// Fehlt bei Servern vor rc.5.
    #[serde(default)]
    nur_einladung: bool,
}

pub async fn entfernen(State(ctx): State<Ctx>, Json(w): Json<Wer>) -> ApiResult {
    let c = ctx.clone();
    let ok_ = blocking(move || c.gaeste.person_entfernen(&w.person)).await?.map_err(ApiError::internal)?;
    ctx.tuer.wecken();
    ok(&json!({ "ok": ok_ }))
}

pub async fn rolle(State(ctx): State<Ctx>, Json(w): Json<NeueRolle>) -> ApiResult {
    let c = ctx.clone();
    c.gaeste.nur_einladung_setzen(w.nur_einladung);
    let ok_ = blocking(move || c.gaeste.rolle(&w.person, w.rolle)).await?.map_err(ApiError::internal)?;
    ctx.tuer.wecken();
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
    let c = ctx.clone();
    let ok_ = blocking(move || c.gaeste.abmelden(&token)).await?.map_err(ApiError::internal)?;
    ctx.tuer.wecken();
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
    blocking(move || {
        // Erst der Link, sonst käme danach noch jemand darüber herein.
        c.tuer.schliessen();
        c.gaeste.alle_entfernen()
    })
    .await?
    .map_err(ApiError::internal)?;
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

/// Eigene Adressen ohne VPN: Das reicht aus dem Haus hinaus.
#[cfg(not(test))]
fn adressen() -> Vec<std::net::IpAddr> {
    eink_device::remote::net::interfaces().into_iter().filter(|i| !i.tunnel).map(|i| i.address).collect()
}

#[cfg(not(test))]
pub fn direkt_neu() -> eink_direkt::Direkt {
    eink_direkt::Direkt::neu(adressen)
}

/// Tests sprechen über die eigene Maschine, auch ohne Netz.
#[cfg(test)]
pub fn direkt_neu() -> eink_direkt::Direkt {
    eink_direkt::Direkt::mit(|| vec![[127, 0, 0, 1].into()], |a| a.is_loopback(), eink_direkt::Fristen::default())
}

/// Die Sitzung, wenn der Rahmen sie noch kennt.
fn bekannt(ctx: &Ctx, headers: &HeaderMap) -> Result<HeaderValue, ApiError> {
    let clock = &ctx.app.clock;
    let wert = headers.get(eink_tunnel::SITZUNG).filter(|v| v.to_str().is_ok_and(|t| ctx.gaeste.person(t, clock.now(), clock.synced()).is_some()));
    wert.cloned().ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "kennt_dich_nicht", eink_tunnel::fehler::satz_vom_rahmen("kennt_dich_nicht")))
}

/// Ein Browser möchte direkt mit dem Rahmen sprechen. Was er darf, entscheidet
/// danach bei jeder Anfrage derselbe Wächter wie über den Server.
pub async fn direkt(State(ctx): State<Ctx>, Extension(via): Extension<Via>, Extension(Wieder(router)): Extension<Wieder>, headers: HeaderMap, body: Bytes) -> ApiResult {
    let aus = || ApiError::new(StatusCode::NOT_FOUND, "direkt_aus", say!(de: "Die direkte Verbindung ist ausgeschaltet.", en: "The direct connection is switched off."));
    let direkt = ctx.direkt.as_ref().ok_or_else(aus)?;
    let wert = bekannt(&ctx, &headers)?;
    let anfrage = eink_tunnel::direkt::Anfrage::lesen(&body).ok_or_else(|| ApiError::invalid(say!(de: "Diese Angaben passen nicht.", en: "These details don’t work.")))?;
    let host = HeaderValue::from_str(&via.host).map_err(ApiError::internal)?;
    let sitzung = wert.to_str().unwrap_or_default().to_string();
    let dienst = eink_direkt::dienst(move |mut q: axum::http::Request<eink_direkt::Koerper>| {
        q.headers_mut().insert(header::HOST, host.clone());
        q.headers_mut().insert(eink_tunnel::SITZUNG, wert.clone());
        answer_away(router.clone(), via.clone(), q)
    });
    match direkt.verbinden(anfrage, sitzung, dienst).await {
        Ok(a) => ok(&a),
        Err(e) => {
            log::info!("direct connection refused: {e:?}");
            Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "direkt_voll", say!(de: "Gerade ist keine direkte Verbindung frei.", en: "No direct connection is free right now.")))
        }
    }
}

/// Ein Browser am selben Internetanschluss möchte wissen, ob dieser Rahmen in
/// seinem Netz steht. Niemand ist angemeldet: Über den Kanal gehen nur Name und
/// Anschluss, und nur, wenn der Browser den Rahmen wirklich erreicht.
pub async fn finden(State(ctx): State<Ctx>, body: Bytes) -> ApiResult {
    let aus = || ApiError::new(StatusCode::NOT_FOUND, "direkt_aus", say!(de: "Die direkte Verbindung ist ausgeschaltet.", en: "The direct connection is switched off."));
    let direkt = ctx.direkt.as_ref().filter(|_| !ctx.app.store.prefs().nearby_hidden).ok_or_else(aus)?;
    let anfrage = eink_tunnel::direkt::Anfrage::lesen(&body).ok_or_else(|| ApiError::invalid(say!(de: "Diese Angaben passen nicht.", en: "These details don’t work.")))?;
    let gruss = eink_tunnel::direkt::Gruss { name: jetzt(&ctx, false).await.name, port: ctx.app.config.port };
    match direkt.gruessen(anfrage, serde_json::to_vec(&gruss).map_err(ApiError::internal)?).await {
        Ok(a) => ok(&a),
        Err(_) => Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "direkt_voll", say!(de: "Gerade ist keine direkte Verbindung frei.", en: "No direct connection is free right now."))),
    }
}

/// Der Server kennt diesen Rahmen nur über IPv4 und möchte wissen, von wo er
/// über IPv6 käme. Nur, solange er sich finden lässt.
pub async fn anschluss(State(ctx): State<Ctx>, Extension(via): Extension<Via>, Json(a): Json<eink_tunnel::direkt::Anschluss>) -> ApiResult {
    if ctx.direkt.is_none() || ctx.app.store.prefs().nearby_hidden {
        return Err(ApiError::old(StatusCode::NOT_FOUND, "not found"));
    }
    if !a.gueltig() {
        return Err(ApiError::invalid(say!(de: "Diese Angaben passen nicht.", en: "These details don’t work.")));
    }
    blocking(move || ctx.app.zentrale.anschluss(&via.host, &a.kennwort)).await??;
    ok(&json!({ "ok": true }))
}

pub async fn direkt_weiter(State(ctx): State<Ctx>, headers: HeaderMap, Path(id): Path<String>) -> ApiResult {
    let wert = bekannt(&ctx, &headers)?;
    let gut = match &ctx.direkt {
        Some(d) if eink_tunnel::direkt::ist_id(&id) => d.weiter(&id, wert.to_str().unwrap_or_default()).await,
        _ => false,
    };
    if !gut {
        return Err(ApiError::missing(say!(de: "Diese Verbindung gibt es nicht mehr.", en: "This connection no longer exists.")));
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}
