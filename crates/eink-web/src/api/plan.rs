use eink_core::say;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use eink_core::{Change, Plan, Segment, Store, StoreError, Target};
use serde::Deserialize;
use serde_json::{json, Value};

use super::designs::{stamp, Part};
use super::Ctx;
use crate::away::Via;
use crate::http::{blocking, ok, ApiError, ApiResult, Json};

fn answer(plan: Plan, rev: String) -> ApiResult {
    let overlaps = eink_schedule::overlaps(&plan);
    ok(&json!({ "plan": plan, "rev": rev, "overlaps": overlaps }))
}

pub async fn get(State(ctx): State<Ctx>) -> ApiResult {
    let (plan, rev) = ctx.app.store.plan();
    answer(plan, rev)
}

#[derive(Deserialize)]
pub struct Put {
    plan: Plan,
    rev: String,
}

pub async fn put(State(ctx): State<Ctx>, via: Option<Extension<Via>>, Json(body): Json<Put>) -> ApiResult {
    if body.plan.entries.len() > 500 || body.plan.playlists.len() > 100 {
        return Err(ApiError::invalid(say!(de: "Der Plan ist zu groß.", en: "The schedule is too large.")));
    }
    if let Err(problems) = eink_schedule::validate(&body.plan) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_plan",
            say!(de: "Der Plan hat noch Fehler.", en: "The schedule still has errors."),
        )
        .with("problems", problems));
    }
    // Ein anderer Plan wechselt meist auch das Bild. Was ohnehin nichts ändert, zählt nicht.
    let (jetzt, rev) = ctx.app.store.plan();
    if via.is_some() && rev == body.rev && jetzt != (Plan { version: jetzt.version, ..body.plan.clone() }) {
        ctx.bremse.nehmen(ctx.app.clock.mono())?;
    }
    let plan = body.plan.clone();
    let store = ctx.app.store.clone();
    let rev = blocking(move || store.set_plan(body.plan, &body.rev)).await?.map_err(|e| {
        match e {
            StoreError::Conflict => ApiError::new(
                StatusCode::CONFLICT,
                "conflict",
                say!(de: "Der Plan wurde inzwischen an einem anderen Gerät geändert.", en: "The schedule has been changed on another device in the meantime."),
            ),
            other => other.into(),
        }
    })?;
    ctx.changed(Change::Plan);
    answer(Plan { version: 1, ..plan }, rev)
}

/// Frühere Pläne, neueste zuerst: `{items, next, total, damaged}`. Der
/// Zeitstempel sagt, bis wann der Plan galt.
pub async fn history(State(ctx): State<Ctx>, Query(q): Query<Part>) -> ApiResult {
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    ok(&ctx.write(move |s| Ok(s.plan_history(q.before.as_deref(), limit))).await?)
}

/// Ein früherer Plan. Zurückholen: mit der aktuellen `rev` an `PUT /api/plan`.
pub async fn version(State(ctx): State<Ctx>, Path(ts): Path<String>) -> ApiResult {
    let missing =
        || ApiError::new(StatusCode::NOT_FOUND, "not_found", say!(de: "Diesen Plan gibt es nicht mehr.", en: "This schedule no longer exists."));
    let ts = stamp(ts).map_err(|_| missing())?;
    let store = ctx.app.store.clone();
    let wanted = ts.clone();
    let plan = blocking(move || store.plan_version(&wanted)).await?.map_err(|e| match e {
        StoreError::NotFound | StoreError::BadName => missing(),
        other => other.into(),
    })?;
    ok(&json!({ "timestamp": ts, "plan": plan }))
}

#[derive(Deserialize)]
pub struct Range {
    #[serde(default)]
    from: String,
    days: Option<i64>,
}

pub async fn timeline(State(ctx): State<Ctx>, Query(q): Query<Range>) -> ApiResult {
    let bad = || ApiError::invalid(say!(de: "Dieser Zeitraum passt nicht.", en: "This time span doesn’t work."));
    let days = q.days.unwrap_or(7);
    if !(1..=92).contains(&days) {
        return Err(bad());
    }
    let zone = ctx.time_zone();
    let from = if q.from.is_empty() {
        ctx.local_now()
    } else if let Ok(t) = q.from.parse::<jiff::Timestamp>() {
        t.to_zoned(zone)
    } else {
        let date: jiff::civil::Date = q.from.parse().map_err(|_| bad())?;
        date.to_zoned(zone).map_err(|_| bad())?
    };
    let to = from.checked_add(jiff::Span::new().try_days(days).map_err(|_| bad())?)
        .map_err(|_| bad())?;
    let store = ctx.app.store.clone();
    let segments = blocking(move || {
        let (plan, _) = store.plan();
        let over = store.state().over;
        let active = store.active_id();
        let segments =
            eink_schedule::timeline(&plan, over.as_ref(), &from, &to, active.as_deref(), &store);
        label(&store, segments)
    })
    .await?;
    ok(&json!({ "segments": segments }))
}

fn label(store: &Store, segments: Vec<Segment>) -> Vec<Value> {
    let designs = store.designs();
    let images = store.images();
    segments
        .into_iter()
        .map(|s| {
            let label = match &s.resolved.target {
                Target::Design(id) => {
                    designs.iter().find(|d| &d.id == id).map_or(id.clone(), |d| d.name.clone())
                }
                Target::Photo(name) => images
                    .iter()
                    .find(|m| &m.filename == name)
                    .map_or(name.clone(), |m| m.original_name.clone()),
                Target::Builtin => "Datum".into(),
            };
            json!({
                "from": s.from, "to": s.to,
                "target": s.resolved.target, "reason": s.resolved.reason,
                "label": label,
            })
        })
        .collect()
}
