//! „Von unterwegs nutzen“, die Seite zu Hause: einrichten, Ja oder Nein, wer
//! Zugang hat, aus und an.

use eink_core::say;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use eink_tunnel::link::GILT;
use eink_tunnel::stand::Art;
use serde::Deserialize;
use serde_json::json;

use super::Ctx;
use crate::http::{blocking, ok, ApiError, ApiResult, Json};
use crate::tuer::NACHHALL;

fn beschreiben(ctx: &Ctx) -> ApiResult {
    let status = ctx.app.zentrale.status()?;
    let (link, frage) = ctx.tuer.zeigen(&status.server, ctx.app.clock.mono());
    let mut out = serde_json::to_value(&status).map_err(ApiError::internal)?;
    out["password_set"] = json!(ctx.app.store.auth_hash().is_some());
    out["link"] = json!(link);
    out["frage"] = json!(frage);
    out["sichern"] = json!(ctx.gaeste.sichern());
    out["diagnose"] = json!(ctx.gaeste.diagnose(ctx.app.clock.now(), ctx.app.clock.synced()));
    out["personen"] = json!(ctx.gaeste.personen());
    ok(&out)
}

/// Führt `f` abseits aus und antwortet mit dem neuen Stand.
async fn tun(ctx: Ctx, f: impl FnOnce(&Ctx) -> ApiResult<()> + Send + 'static) -> ApiResult {
    blocking(move || f(&ctx).and_then(|()| beschreiben(&ctx))).await?
}

pub async fn get(State(ctx): State<Ctx>) -> ApiResult {
    tun(ctx, |_| Ok(())).await
}

#[derive(Deserialize)]
pub struct Wanted {
    an: Option<bool>,
    server: Option<String>,
    /// Haken „Nutzung des Displays sichern“.
    sichern: Option<bool>,
    /// „Diagnose erlauben“, endet nach sieben Tagen von selbst.
    diagnose: Option<bool>,
}

pub async fn patch(State(ctx): State<Ctx>, Json(body): Json<Wanted>) -> ApiResult {
    tun(ctx, move |ctx| {
        let vorher = ctx.app.zentrale.status()?.server;
        if (body.sichern == Some(true) || body.diagnose == Some(true)) && (ctx.gaeste.leer() || body.an == Some(false)) {
            return Err(ApiError::new(StatusCode::CONFLICT, "setup_first", say!(de: "Richte zuerst den Zugang von unterwegs ein.", en: "Set up access from away first.")));
        }
        if body.diagnose == Some(true) && !ctx.app.clock.synced() {
            return Err(ApiError::new(StatusCode::CONFLICT, "no_time", say!(de: "Der Rahmen kennt die Uhrzeit noch nicht. Versuche es gleich noch einmal.", en: "The frame doesn’t know the time yet. Try again in a moment.")));
        }
        if body.an == Some(true) {
            passwort(ctx)?;
        }
        let nachher = ctx.app.zentrale.set(body.an, body.server)?;
        if body.an == Some(false) {
            ctx.tuer.schliessen();
        }
        // Wer trennt, soll nach dem Einschalten nicht unbemerkt wieder melden.
        if let Some(an) = body.sichern.or(body.an.filter(|an| !an)) {
            ctx.gaeste.sichern_setzen(an).map_err(ApiError::internal)?;
            ctx.tuer.wecken();
        }
        if let Some(an) = body.diagnose.or(body.an.filter(|an| !an)) {
            ctx.gaeste.diagnose_setzen(an, ctx.app.clock.now()).map_err(ApiError::internal)?;
            ctx.tuer.wecken();
        }
        if nachher.server != vorher {
            // Wer über den alten Server hereinkam, hat hier nichts mehr verloren.
            ctx.gaeste.alle_entfernen().map_err(ApiError::internal)?;
        }
        Ok(())
    })
    .await
}

/// „Das wird übertragen“: dieselbe Liste, die der Server bekäme.
pub async fn diagnose(State(ctx): State<Ctx>) -> ApiResult {
    blocking(move || ok(&crate::diagnose::liste(&ctx))).await?
}

fn passwort(ctx: &Ctx) -> ApiResult<()> {
    if ctx.app.store.auth_hash().is_some() {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::CONFLICT,
        "password_first",
        say!(de: "Lege zuerst ein Passwort für den Rahmen fest. Ohne Passwort gibt es keinen Zugriff von unterwegs.", en: "Set a password for the frame first. Without one there is no access from away."),
    ))
}

#[derive(Default, Deserialize)]
pub struct Einrichten {
    /// Alle bisherigen Personen verlieren den Zugang, aber erst mit dem Ja.
    #[serde(default)]
    neu: bool,
}

pub async fn einrichten(State(ctx): State<Ctx>, Json(body): Json<Einrichten>) -> ApiResult {
    tun(ctx, move |ctx| {
        passwort(ctx)?;
        if body.neu {
            ctx.app.zentrale.neuer_schluessel()?;
        }
        ctx.app.zentrale.einrichten(GILT)?;
        let schluessel = ctx.app.zentrale.schluessel().ok_or_else(|| ApiError::internal("no key"))?;
        let art = if body.neu || ctx.gaeste.leer() { Art::Neu } else { Art::Dazu };
        ctx.tuer.oeffnen(art, &schluessel, ctx.app.clock.mono()).map_err(ApiError::internal)
    })
    .await
}

pub async fn abbrechen(State(ctx): State<Ctx>) -> ApiResult {
    tun(ctx, |ctx| {
        ctx.tuer.schliessen();
        ctx.app.zentrale.einrichten_ende();
        Ok(())
    })
    .await
}

#[derive(Deserialize)]
pub struct Antwort {
    nr: u64,
    ja: bool,
    #[serde(default)]
    sichern: bool,
}

pub async fn antwort(State(ctx): State<Ctx>, Json(body): Json<Antwort>) -> ApiResult {
    tun(ctx, move |ctx| {
        let clock = &ctx.app.clock;
        let nehmen = |art, v: &_| ctx.gaeste.aufnehmen(art, v, body.sichern, clock.now(), clock.synced());
        match ctx.tuer.entscheiden(body.nr, body.ja, clock.mono(), nehmen).map_err(ApiError::internal)? {
            // Bis der Server den Rahmen eingetragen hat, darf er noch in den Vorraum.
            Some(true) => {
                ctx.app.zentrale.neuer_schluessel_gilt()?;
                ctx.app.zentrale.einrichten(NACHHALL.as_secs() as u32)?;
            }
            Some(false) => nein(ctx),
            None => return Err(ApiError::new(StatusCode::GONE, "vorbei", say!(de: "Diese Anfrage gibt es nicht mehr. Erzeuge einen neuen Link.", en: "This request no longer exists. Create a new link."))),
        }
        Ok(())
    })
    .await
}

/// Der Server soll das Nein noch erfahren, bevor sich ein freier Rahmen trennt.
fn nein(ctx: &Ctx) {
    let c = ctx.clone();
    let spaeter = std::thread::Builder::new().name("nein".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(1));
        // Nicht, wenn inzwischen jemand einen neuen Link erzeugt hat.
        if c.tuer.angebot(c.app.clock.mono()).is_none() {
            c.app.zentrale.einrichten_ende();
        }
    });
    if spaeter.is_err() {
        ctx.app.zentrale.einrichten_ende();
    }
}

/// Ohne Personen braucht es auch keine Verbindung.
fn aufraeumen(ctx: &Ctx) -> ApiResult<()> {
    if ctx.gaeste.leer() {
        ctx.tuer.schliessen();
        ctx.app.zentrale.set(Some(false), None)?;
    }
    Ok(())
}

pub async fn person_entfernen(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    tun(ctx, move |ctx| {
        ctx.gaeste.person_entfernen(&id).map_err(ApiError::internal)?;
        aufraeumen(ctx)
    })
    .await
}

#[derive(Deserialize)]
pub struct Mehr {
    rolle: crate::gaeste::Rolle,
    ja: bool,
}

/// Ja oder Nein dazu, dass jemand mehr darf.
pub async fn person_rolle(State(ctx): State<Ctx>, Path(id): Path<String>, Json(m): Json<Mehr>) -> ApiResult {
    tun(ctx, move |ctx| match ctx.gaeste.wunsch(&id, m.rolle, m.ja).map_err(ApiError::internal)? {
        true => Ok(()),
        false => Err(ApiError::new(StatusCode::GONE, "vorbei", say!(de: "Diese Anfrage gibt es nicht mehr.", en: "This request no longer exists."))),
    })
    .await
}

pub async fn person_gesehen(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    tun(ctx, move |ctx| ctx.gaeste.gesehen(&id).map_err(ApiError::internal)).await
}

pub async fn geraet_entfernen(State(ctx): State<Ctx>, Path(id): Path<String>) -> ApiResult {
    tun(ctx, move |ctx| {
        ctx.gaeste.geraet_entfernen(&id).map_err(ApiError::internal)?;
        Ok(())
    })
    .await
}
