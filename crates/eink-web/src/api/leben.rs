//! Lebensdauer des Displays: Übersicht, „Display getauscht“, die tägliche
//! Meldung an den Server und seine Antwort.

use eink_core::say;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use eink_core::leben::{Beginn, Frueher};
use eink_core::{Counts, PanelFound, StoreError};
use eink_tunnel::stand::{self, Leben, Zaehler};
use jiff::Timestamp;
use serde_json::json;

use super::Ctx;
use crate::away::Via;
use crate::http::{blocking, ok, ApiError, ApiResult, Json};

fn plus(a: Counts, b: Counts) -> Counts {
    Counts { full: a.full + b.full, gray: a.gray + b.gray, fast: a.fast + b.fast, partial: a.partial + b.partial }
}

fn draussen(c: Counts) -> Zaehler {
    Zaehler { voll: c.full, grau: c.gray, schnell: c.fast, teil: c.partial }
}

/// Selbst gezählt, samt der Schätzung aus der Zeit vor dem Zähler.
fn eigene(w: &eink_core::Wear) -> Counts {
    plus(w.totals, Counts { full: w.before, ..Counts::default() })
}

fn modell(ctx: &Ctx) -> Option<String> {
    match ctx.app.display.found() {
        PanelFound::Ready(r) => Some(r.display_type),
        _ => None,
    }
}

/// `zaehler` steht wie auf der Karte und kann der Anzeige unter „Display“ um
/// höchstens sechs Stunden nachlaufen.
pub async fn get(State(ctx): State<Ctx>, via: Option<Extension<Via>>) -> ApiResult {
    let (w, l) = (ctx.app.store.wear(), ctx.app.store.leben());
    let f = l.frueher;
    let eigen = eigene(&w);
    let seit = [w.since.as_second(), f.seit].into_iter().filter(|s| *s > 0).min();
    let mut out = json!({
        "zaehler": draussen(eigen),
        "frueher": draussen(f.zaehler),
        "summe": draussen(plus(eigen, f.zaehler)),
        "seit": seit,
        "stunden": l.sekunden / 3600 + f.stunden,
        "starts": u64::from(l.starts) + f.starts,
        "display": modell(&ctx),
        "prognose": ctx.app.engine.status().wear.forecast,
    });
    // Unterwegs nur, ob der Haken gesetzt ist, sonst nichts über die Meldung.
    out["sichern"] = json!({ "an": ctx.gaeste.sichern().an });
    if via.is_none() {
        out["sichern"] = json!(ctx.gaeste.sichern());
        out["rueckgaengig_bis"] = json!(l.rueckgaengig_bis(ctx.now().as_second()));
    }
    ok(&out)
}

async fn tauschen(ctx: Ctx, zurueck: bool) -> ApiResult {
    let engine = ctx.app.engine.clone();
    blocking(move || engine.display_getauscht(zurueck)).await??;
    get(State(ctx), None).await
}

pub async fn getauscht(State(ctx): State<Ctx>) -> ApiResult {
    tauschen(ctx, false).await
}

pub async fn zurueck(State(ctx): State<Ctx>) -> ApiResult {
    tauschen(ctx, true).await
}

/// Die Meldung, wenn der Haken gesetzt und sie heute noch nicht heraus ist.
/// Der Zeitpunkt liegt vorher auf der Karte: Lieber fehlt ein Tag, als dass
/// ein Rahmen mit wackliger Leitung ständig meldet.
pub async fn faellig(ctx: &Ctx) -> Option<Leben> {
    if !ctx.app.clock.synced() || !ctx.gaeste.meldung_faellig(ctx.now()) {
        return None;
    }
    let l = bauen(ctx).filter(Leben::gueltig)?;
    let (c, now) = (ctx.clone(), ctx.now());
    match blocking(move || c.gaeste.melden(now)).await {
        Ok(Ok(true)) => Some(l),
        Ok(Ok(false)) => None,
        Ok(Err(e)) => {
            log::warn!("Meldung zur Lebensdauer verschoben: {e}");
            None
        }
        Err(_) => None,
    }
}

fn bauen(ctx: &Ctx) -> Option<Leben> {
    let (w, l) = (ctx.app.store.wear(), ctx.app.store.leben());
    let now = ctx.now().as_second();
    Some(Leben {
        serie: l.serie,
        beginn: match l.beginn {
            Beginn::Karte => stand::Beginn::Karte,
            Beginn::Display => stand::Beginn::Display,
        },
        seit: if w.since == Timestamp::UNIX_EPOCH { now } else { w.since.as_second() },
        hardware: ctx.app.zentrale.hardware()?,
        display: modell(ctx)?,
        zaehler: draussen(eigene(&w)),
        stunden: u32::try_from(l.sekunden / 3600).unwrap_or(u32::MAX),
        starts: l.starts,
        grad: None,
    })
}

/// `POST /leitung/leben`: was frühere Speicherkarten gezählt haben.
pub async fn vom_server(State(ctx): State<Ctx>, Json(f): Json<stand::Frueher>) -> ApiResult {
    if !ctx.gaeste.sichern().gemeldet_mit_haken() {
        return Err(ApiError::new(StatusCode::CONFLICT, "nicht_gewollt", say!(de: "Dieser Rahmen sichert die Nutzung seines Displays nicht.", en: "This frame doesn’t save how its display is used.")));
    }
    if !ctx.app.clock.synced() {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_time", say!(de: "Der Rahmen kennt die Uhrzeit noch nicht.", en: "The frame doesn’t know the time yet.")));
    }
    let z = f.frueher;
    let neu = Frueher {
        zaehler: Counts { full: z.voll, gray: z.grau, fast: z.schnell, partial: z.teil },
        stunden: f.stunden,
        starts: f.starts,
        seit: f.seit,
    };
    let now = ctx.now().as_second();
    let c = ctx.clone();
    let grund = blocking(move || {
        let w = c.app.store.wear();
        let mut grund = None;
        let r = c.app.store.edit_leben(|l| {
            grund = l.uebernehmen(&neu, &w, now).err();
            Ok::<_, StoreError>(())
        });
        r.map(|()| grund)
    })
    .await??;
    match grund {
        None => ok(&json!({ "ok": true })),
        Some(warum) => {
            log::warn!("Rejected the earlier count from the server: {}", warum.en);
            Err(ApiError::new(StatusCode::BAD_REQUEST, "unplausibel", warum))
        }
    }
}
