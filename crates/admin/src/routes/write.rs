//! Admin mutations. Each one requires a reason, `X-Terra-CSRF: 1`, and `Idempotency-Key`.

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::act::{self, Side, Spec};
use crate::db;
use crate::error::ApiError;
use crate::gate::{ClientIp, Operator};
use crate::names;
use crate::ops;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/api/players/{id}/suspend", post(suspend))
        .route("/admin/api/players/{id}/unsuspend", post(unsuspend))
        .route("/admin/api/players/{id}/logout", post(logout))
        .route("/admin/api/players/{id}/reset-name", post(reset_name))
        .route(
            "/admin/api/players/{id}/adjust-balance",
            post(adjust_balance),
        )
        .route("/admin/api/players/{id}/refund", post(refund))
        .route("/admin/api/players/{id}/move", post(move_avatar))
        .route("/admin/api/players/{id}/end-travel", post(end_travel))
        .route("/admin/api/players/{id}/end-training", post(end_training))
        .route(
            "/admin/api/players/{id}/reset-onboarding",
            post(reset_onboarding),
        )
        .route("/admin/api/players/{id}/erase", post(erase))
        .route("/admin/api/plots/{id}/transfer", post(transfer_plot))
        .route("/admin/api/plots/{id}/return", post(return_plot))
        .route("/admin/api/plots/{id}/clear-arrears", post(clear_arrears))
        .route("/admin/api/plots/{id}/cancel-auction", post(cancel_auction))
        .route("/admin/api/plots/{id}/bankrupt", post(bankrupt))
        .route("/admin/api/plots/{id}/damage", post(damage))
        .route("/admin/api/plots/{id}/freeze", post(freeze))
        .route("/admin/api/plots/{id}/landmark", post(landmark))
        .route("/admin/api/businesses/{id}/close", post(close_business))
        .route("/admin/api/businesses/{id}/rename", post(rename_business))
        .route(
            "/admin/api/businesses/{id}/settings",
            post(business_settings),
        )
        .route(
            "/admin/api/businesses/{id}/transfer",
            post(transfer_business),
        )
        .route("/admin/api/cities/{id}/lever", post(lever))
        .route("/admin/api/cities/{id}/npc-council", post(npc_council))
        .route(
            "/admin/api/cities/{id}/councillors/{account}/remove",
            post(remove_councillor),
        )
        .route(
            "/admin/api/cities/{id}/elections/{election}/cancel",
            post(cancel_election),
        )
        .route(
            "/admin/api/cities/{id}/elections/{election}/reschedule",
            post(reschedule_election),
        )
        .route(
            "/admin/api/cities/{id}/recompute-members",
            post(recompute_members),
        )
        .route("/admin/api/cities/{id}/active", post(city_active))
        .route("/admin/api/tick/pause", post(tick_pause))
        .route("/admin/api/tick/resume", post(tick_resume))
        .route("/admin/api/tick/retry", post(tick_retry))
        .route("/admin/api/tick/reenqueue", post(tick_reenqueue))
        .route("/admin/api/config/rollback", post(rollback))
        .route("/admin/api/config/flags", post(flags))
        .route("/admin/api/config/simulate", post(simulate))
        .route("/admin/api/reality/refresh", post(reality_refresh))
        .route(
            "/admin/api/reality/{country}/override",
            post(reality_override),
        )
        .route("/admin/api/hazards/{id}/ignore", post(ignore_hazard))
        .route("/admin/api/hazards/{id}/reprocess", post(reprocess_hazard))
        .route("/admin/api/hazards/test", post(test_hazard))
        .route("/admin/api/broadcast", post(broadcast))
        .route("/admin/api/pipelines/weather", post(weather_run))
}

#[derive(Debug, Deserialize, Default)]
struct PreviewQuery {
    preview: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Mutation {
    reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    amount_centi: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tx_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    city_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to_account: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    payment_centi: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    damage: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frozen: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bankrupt: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    landmark: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    price_level: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hours: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    staff: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lever: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hour: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    city: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    days: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    severity: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lon: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lat: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    radius_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    params: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    closes_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    category: Option<String>,
}

#[allow(
    clippy::too_many_arguments,
    reason = "one call site per mutation, each field distinct"
)]
fn spec_for(
    operator: &Operator,
    headers: &HeaderMap,
    client: &ClientIp,
    preview: bool,
    body: &Mutation,
    action: &'static str,
    target_kind: &'static str,
    target_id: String,
) -> Result<Spec, ApiError> {
    let csrf = headers
        .get("x-terra-csrf")
        .and_then(|value| value.to_str().ok());
    if csrf != Some("1") {
        return Err(ApiError::validation("csrf"));
    }
    let idem = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .trim()
        .to_owned();
    if idem.is_empty() || idem.chars().count() > 200 {
        return Err(ApiError::validation("idempotency_key"));
    }
    let reason = body.reason.trim();
    if reason.is_empty() || reason.chars().count() > 500 {
        return Err(ApiError::validation("reason"));
    }
    let request = serde_json::to_value(body).map_err(|_| ApiError::validation("body"))?;
    Ok(Spec {
        admin: operator.name.clone(),
        action,
        target_kind,
        target_id,
        reason: reason.to_owned(),
        request,
        ip: Some(client.0.to_string()),
        preview,
        idem,
    })
}

fn preview_of(query: &PreviewQuery) -> bool {
    query.preview.unwrap_or(false)
}

async fn seed(state: &AppState) -> db::CitySeed {
    ops::city_seed(ops::load_bundle(state).await.ok().as_ref())
}

async fn suspend(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "player.suspend",
        "account",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::set_account_status(tx, id, "suspended").await })
    })
    .await
}

async fn unsuspend(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "player.unsuspend",
        "account",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::set_account_status(tx, id, "active").await })
    })
    .await
}

async fn logout(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "player.logout",
        "account",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::bump_session(tx, id).await })
    })
    .await
}

async fn reset_name(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let bundle = ops::load_bundle(&state).await?;
    let name = names::display_name(&bundle, "en").map_err(ApiError::validation)?;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "player.reset_name",
        "account",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::set_display_name(tx, id, &name).await })
    })
    .await
}

async fn adjust_balance(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let amount = body
        .amount_centi
        .ok_or_else(|| ApiError::validation("amount"))?;
    let admin = operator.name.clone();
    let reason = body.reason.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "player.adjust_balance",
        "account",
        id.to_string(),
    )?;
    let idem = db::leg_key(&spec.admin, spec.action, &spec.idem);
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(
            async move { db::adjust_balance(tx, id, amount, &admin, &reason, Some(idem)).await },
        )
    })
    .await
}

async fn refund(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let tx_id = body.tx_id.ok_or_else(|| ApiError::validation("tx_id"))?;
    let admin = operator.name.clone();
    let reason = body.reason.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "player.refund",
        "account",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::refund_tx(tx, id, tx_id, &admin, &reason).await })
    })
    .await
}

async fn move_avatar(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let city_id = body.city_id;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "player.move",
        "account",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::move_to_centre(tx, id, city_id).await })
    })
    .await
}

async fn end_travel(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "player.end_travel",
        "account",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::end_travel(tx, id).await })
    })
    .await
}

async fn end_training(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "player.end_training",
        "account",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::end_training(tx, id).await })
    })
    .await
}

async fn reset_onboarding(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "player.reset_onboarding",
        "account",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::reset_onboarding(tx, id).await })
    })
    .await
}

async fn erase(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let admin = operator.name.clone();
    let reason = body.reason.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "player.erase",
        "account",
        id.to_string(),
    )?;
    let idem = db::leg_key(&spec.admin, spec.action, &spec.idem);
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::erase_account(tx, id, &admin, &reason, idem).await })
    })
    .await
}

async fn transfer_plot(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<String>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let to_account = body
        .to_account
        .ok_or_else(|| ApiError::validation("to_account"))?;
    let payment = body.payment_centi.unwrap_or(0);
    let admin = operator.name.clone();
    let reason = body.reason.clone();
    let plot = id.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "plot.transfer",
        "plot",
        id,
    )?;
    let idem = db::leg_key(&spec.admin, spec.action, &spec.idem);
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move {
            db::transfer_plot(tx, &plot, to_account, payment, &admin, &reason, idem).await
        })
    })
    .await
}

async fn return_plot(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<String>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let admin = operator.name.clone();
    let reason = body.reason.clone();
    let plot = id.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "plot.return",
        "plot",
        id,
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::return_plot(tx, &plot, &admin, &reason).await })
    })
    .await
}

async fn clear_arrears(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<String>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let plot = id.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "plot.clear_arrears",
        "plot",
        id,
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::clear_arrears(tx, &plot).await })
    })
    .await
}

async fn cancel_auction(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<String>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let admin = operator.name.clone();
    let reason = body.reason.clone();
    let plot = id.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "plot.cancel_auction",
        "plot",
        id,
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::cancel_auction(tx, &plot, &admin, &reason).await })
    })
    .await
}

async fn bankrupt(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<String>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let flag = body
        .bankrupt
        .ok_or_else(|| ApiError::validation("bankrupt"))?;
    let plot = id.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "plot.bankrupt",
        "plot",
        id,
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::set_bankrupt(tx, &plot, flag).await })
    })
    .await
}

async fn damage(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<String>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let amount = body.damage.ok_or_else(|| ApiError::validation("damage"))?;
    let plot = id.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "plot.damage",
        "plot",
        id,
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::set_damage(tx, &plot, amount).await })
    })
    .await
}

async fn freeze(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<String>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let flag = body.frozen.ok_or_else(|| ApiError::validation("frozen"))?;
    let plot = id.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "plot.freeze",
        "plot",
        id,
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::set_frozen(tx, &plot, flag).await })
    })
    .await
}

async fn landmark(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<String>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let flag = body
        .landmark
        .ok_or_else(|| ApiError::validation("landmark"))?;
    let plot = id.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "plot.landmark",
        "plot",
        id,
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::set_landmark(tx, &plot, flag).await })
    })
    .await
}

async fn close_business(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "business.close",
        "business",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::close_business(tx, id).await })
    })
    .await
}

async fn rename_business(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let bundle = ops::load_bundle(&state).await?;
    let category = body
        .category
        .clone()
        .ok_or_else(|| ApiError::validation("category"))?;
    let parts = names::business_parts(&bundle, "en", &category).map_err(ApiError::validation)?;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "business.rename",
        "business",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::rename_business(tx, id, &parts).await })
    })
    .await
}

async fn business_settings(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let price = body
        .price_level
        .clone()
        .ok_or_else(|| ApiError::validation("price_level"))?;
    let hours = body
        .hours
        .clone()
        .ok_or_else(|| ApiError::validation("hours"))?;
    let staff = body.staff.ok_or_else(|| ApiError::validation("staff"))?;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "business.settings",
        "business",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::set_business_settings(tx, id, &price, &hours, staff).await })
    })
    .await
}

async fn transfer_business(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<Uuid>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let to_account = body
        .to_account
        .ok_or_else(|| ApiError::validation("to_account"))?;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "business.transfer",
        "business",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::transfer_business(tx, id, to_account).await })
    })
    .await
}

async fn lever(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<i64>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let name = body
        .lever
        .clone()
        .ok_or_else(|| ApiError::validation("lever"))?;
    let value = body
        .value
        .clone()
        .ok_or_else(|| ApiError::validation("value"))?;
    let planted = seed(&state).await;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "city.lever",
        "city",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::CityLevers(id), move |tx| {
        Box::pin(async move { db::set_lever(tx, id, &name, &value, planted).await })
    })
    .await
}

async fn npc_council(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<i64>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let planted = seed(&state).await;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "city.npc_council",
        "city",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::force_npc_council(tx, id, planted).await })
    })
    .await
}

async fn remove_councillor(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path((id, account)): Path<(i64, Uuid)>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "city.remove_councillor",
        "city",
        account.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::remove_councillor(tx, id, account).await })
    })
    .await
}

async fn cancel_election(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path((_city, election)): Path<(i64, Uuid)>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "city.cancel_election",
        "city",
        election.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::reschedule_election(tx, election, true, None).await })
    })
    .await
}

async fn reschedule_election(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path((_city, election)): Path<(i64, Uuid)>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let when = body
        .closes_at
        .ok_or_else(|| ApiError::validation("closes_at"))?;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "city.reschedule_election",
        "city",
        election.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::reschedule_election(tx, election, false, Some(when)).await })
    })
    .await
}

async fn recompute_members(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<i64>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "city.recompute_members",
        "city",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::recompute_members(tx, id).await })
    })
    .await
}

async fn city_active(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<i64>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let active = body.active.ok_or_else(|| ApiError::validation("active"))?;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "city.active",
        "city",
        id.to_string(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::set_city_active(tx, id, active).await })
    })
    .await
}

async fn tick_pause(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "tick.pause",
        "tick",
        String::from("scheduler"),
    )?;
    let outcome = act::planned(json!({"paused": true}), "config");
    act::commit(&state, spec, Side::TickPaused(true), move |_tx| {
        Box::pin(async move { Ok(outcome) })
    })
    .await
}

async fn tick_resume(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "tick.resume",
        "tick",
        String::from("scheduler"),
    )?;
    let outcome = act::planned(json!({"paused": false}), "config");
    act::commit(&state, spec, Side::TickPaused(false), move |_tx| {
        Box::pin(async move { Ok(outcome) })
    })
    .await
}

async fn tick_retry(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let city_id = body
        .city_id
        .ok_or_else(|| ApiError::validation("city_id"))?;
    let hour = body.hour.ok_or_else(|| ApiError::validation("hour"))?;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "tick.retry",
        "tick",
        city_id.to_string(),
    )?;
    let side = Side::Enqueue {
        city_id,
        hours: vec![hour],
    };
    act::commit(&state, spec, side, move |tx| {
        Box::pin(async move { db::clear_tick_range(tx, city_id, hour, hour).await })
    })
    .await
}

async fn tick_reenqueue(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let city_id = body
        .city_id
        .ok_or_else(|| ApiError::validation("city_id"))?;
    let from = body.from.ok_or_else(|| ApiError::validation("from"))?;
    let to = body.to.ok_or_else(|| ApiError::validation("to"))?;
    let hours = ops::hour_range(from, to)?;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "tick.reenqueue",
        "tick",
        city_id.to_string(),
    )?;
    let side = Side::Enqueue { city_id, hours };
    act::commit(&state, spec, side, move |tx| {
        Box::pin(async move { db::clear_tick_range(tx, city_id, from, to).await })
    })
    .await
}

async fn rollback(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let version = body
        .version
        .ok_or_else(|| ApiError::validation("version"))?;
    let bundle = ops::archived_bundle(&state, version).await?;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "config.rollback",
        "config",
        version.to_string(),
    )?;
    let outcome = act::planned(json!({"rollback_of": version}), "config");
    act::commit(&state, spec, Side::Publish(Box::new(bundle)), move |_tx| {
        Box::pin(async move { Ok(outcome) })
    })
    .await
}

async fn flags(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let name = body
        .name
        .clone()
        .ok_or_else(|| ApiError::validation("name"))?;
    let enabled = body
        .enabled
        .ok_or_else(|| ApiError::validation("enabled"))?;
    let mut bundle = ops::load_bundle(&state).await?;
    ops::set_flag(&mut bundle, &name, enabled)?;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "config.flag",
        "config",
        name.clone(),
    )?;
    let outcome = act::planned(json!({"name": name, "enabled": enabled}), "config");
    act::commit(&state, spec, Side::Publish(Box::new(bundle)), move |_tx| {
        Box::pin(async move { Ok(outcome) })
    })
    .await
}

async fn simulate(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let city = body.city.clone().unwrap_or_else(|| String::from("sample"));
    let days = body.days.unwrap_or(7);
    if days == 0 || days > 365 {
        return Err(ApiError::validation("days"));
    }
    let bundle = match body.version {
        Some(version) => ops::archived_bundle(&state, version).await?,
        None => ops::load_bundle(&state).await?,
    };
    let (reality, from_db) = ops::reality_for(&state, "HU").await;
    let mut report = ops::simulate(&bundle, &reality, &city, days)?;
    if let Some(object) = report.as_object_mut() {
        object.insert(
            String::from("reality"),
            json!(if from_db { "snapshot" } else { "sample" }),
        );
    }
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "config.simulate",
        "config",
        city.clone(),
    )?;
    let outcome = act::planned(report, "config");
    act::commit(&state, spec, Side::None, move |_tx| {
        Box::pin(async move { Ok(outcome) })
    })
    .await
}

async fn reality_refresh(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let requested_by = operator.name.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "reality.refresh",
        "reality",
        String::from("all"),
    )?;
    let outcome = act::planned(json!({"requested_by": requested_by}), "reality");
    let payload = json!({"requested_by": operator.name});
    act::commit(
        &state,
        spec,
        Side::Core {
            subject: String::from("admin.reality.refresh"),
            payload,
        },
        move |_tx| Box::pin(async move { Ok(outcome) }),
    )
    .await
}

async fn reality_override(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(country): Path<String>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let mut data = body.data.clone().unwrap_or_else(|| json!({}));
    stamp_override(&mut data);
    let country_code = country.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "reality.override",
        "reality",
        country,
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::insert_reality(tx, &country_code, &data).await })
    })
    .await
}

fn stamp_override(data: &mut Value) {
    if !data.is_object() {
        *data = json!({});
    }
    let Some(object) = data.as_object_mut() else {
        return;
    };
    let sources = object.entry("sources").or_insert_with(|| json!({}));
    if let Some(sources) = sources.as_object_mut() {
        sources.insert(String::from("override"), json!("admin"));
    }
}

async fn ignore_hazard(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<String>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let event_id = id.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "hazard.ignore",
        "hazard",
        id,
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::ignore_hazard(tx, &event_id).await })
    })
    .await
}

async fn reprocess_hazard(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Path(id): Path<String>,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let event_id = id.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "hazard.reprocess",
        "hazard",
        id,
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::reprocess_hazard(tx, &event_id).await })
    })
    .await
}

async fn test_hazard(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let bundle = ops::load_bundle(&state).await?;
    if !bundle.features.flags.admin_test_hazards {
        return Err(ApiError::forbidden());
    }
    let kind = body
        .kind
        .clone()
        .ok_or_else(|| ApiError::validation("kind"))?;
    let severity = body
        .severity
        .ok_or_else(|| ApiError::validation("severity"))?;
    let lon = body.lon.ok_or_else(|| ApiError::validation("lon"))?;
    let lat = body.lat.ok_or_else(|| ApiError::validation("lat"))?;
    let radius = body.radius_m.unwrap_or(500.0);
    let event_id = format!("admin-{}", Uuid::now_v7());
    let source = json!({"override": "admin", "admin": operator.name});
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "hazard.test",
        "hazard",
        event_id.clone(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move {
            db::insert_hazard(tx, &event_id, &kind, severity, lon, lat, radius, &source).await
        })
    })
    .await
}

async fn broadcast(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let scope = body.scope.clone().unwrap_or_else(|| String::from("all"));
    let key = body
        .key
        .clone()
        .ok_or_else(|| ApiError::validation("key"))?;
    let bundle = ops::load_bundle(&state).await.ok();
    let allowed = ops::system_keys(bundle.as_ref());
    if !allowed.iter().any(|item| item == &key) {
        return Err(ApiError::validation("key"));
    }
    let params = body.params.clone().unwrap_or_else(|| json!({}));
    let city_id = body.city_id;
    let account = body.account_id;
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "broadcast.system",
        "account",
        key.clone(),
    )?;
    act::commit(&state, spec, Side::None, move |tx| {
        Box::pin(async move { db::broadcast(tx, &scope, city_id, account, &key, &params).await })
    })
    .await
}

async fn weather_run(
    State(state): State<AppState>,
    operator: Operator,
    client: ClientIp,
    Query(query): Query<PreviewQuery>,
    headers: HeaderMap,
    Json(body): Json<Mutation>,
) -> Result<Json<Value>, ApiError> {
    let requested_by = operator.name.clone();
    let spec = spec_for(
        &operator,
        &headers,
        &client,
        preview_of(&query),
        &body,
        "pipeline.weather",
        "config",
        String::from("weather"),
    )?;
    let outcome = act::planned(json!({"requested_by": requested_by}), "weather");
    let payload = json!({"requested_by": operator.name});
    act::commit(
        &state,
        spec,
        Side::Core {
            subject: String::from("admin.weather.run"),
            payload,
        },
        move |_tx| Box::pin(async move { Ok(outcome) }),
    )
    .await
}
