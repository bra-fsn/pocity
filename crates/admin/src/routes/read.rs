//! Read-only admin screens.

use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::db;
use crate::error::ApiError;
use crate::gate::Operator;
use crate::ops;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/api/overview", get(overview))
        .route("/admin/api/players", get(players))
        .route("/admin/api/players/{id}", get(player))
        .route("/admin/api/players/{id}/ledger", get(player_ledger))
        .route("/admin/api/plots/{id}", get(plot))
        .route("/admin/api/businesses", get(businesses))
        .route("/admin/api/businesses/{id}", get(business))
        .route("/admin/api/cities", get(cities))
        .route("/admin/api/cities/{id}", get(city))
        .route("/admin/api/cities/{id}/hourly", get(city_hourly))
        .route("/admin/api/tick", get(tick))
        .route("/admin/api/config", get(config))
        .route("/admin/api/config/history", get(config_history))
        .route("/admin/api/config/diff", get(config_diff))
        .route("/admin/api/config/scheduled", get(config_scheduled))
        .route("/admin/api/reality", get(reality))
        .route("/admin/api/reality/{country}", get(reality_country))
        .route("/admin/api/hazards", get(hazards))
        .route("/admin/api/pipelines", get(pipelines))
        .route("/admin/api/audit", get(audit))
        .route("/admin/api/audit.csv", get(audit_csv))
        .route("/admin/api/audit/{id}", get(audit_one))
}

#[derive(Debug, Deserialize, Default)]
struct PageQuery {
    q: Option<String>,
    sort: Option<String>,
    desc: Option<bool>,
    limit: Option<i64>,
    offset: Option<i64>,
    status: Option<String>,
    kind: Option<String>,
    account: Option<String>,
    plot_id: Option<String>,
    city_id: Option<i64>,
    category: Option<String>,
    admin: Option<String>,
    action: Option<String>,
    target: Option<String>,
    a: Option<u64>,
    b: Option<u64>,
}

fn limit_of(value: Option<i64>) -> i64 {
    value.unwrap_or(50).clamp(1, 200)
}

fn offset_of(value: Option<i64>) -> i64 {
    value.unwrap_or(0).max(0)
}

async fn overview(
    State(state): State<AppState>,
    _operator: Operator,
) -> Result<Json<Value>, ApiError> {
    let mut body = db::overview(&state.pool).await?;
    let bundle = ops::load_bundle(&state).await.ok();
    let paused = ops::tick_paused(&state).await;
    let queue = ops::tick_queue_depth(&state).await;
    let health = json!({
        "api": probe(&state, &state.health.api).await,
        "rt": probe(&state, &state.health.rt).await,
        "tick": probe(&state, &state.health.tick).await,
        "snapshot": probe(&state, &state.health.snapshot).await,
    });
    if let Some(object) = body.as_object_mut() {
        object.insert(String::from("game_time"), json!(state.clock.now()));
        object.insert(
            String::from("acceleration"),
            json!(state.clock.acceleration()),
        );
        object.insert(
            String::from("config_version"),
            json!(bundle.as_ref().map(|item| item.version)),
        );
        object.insert(String::from("tick_paused"), json!(paused));
        object.insert(String::from("tick_queue_depth"), json!(queue));
        object.insert(String::from("services"), health);
        object.insert(
            String::from("grafana"),
            json!("/admin/grafana/d/admin-overview/admin-overview"),
        );
    }
    Ok(Json(body))
}

async fn probe(state: &AppState, url: &str) -> bool {
    state
        .http
        .get(url)
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .is_ok_and(|response| response.status().is_success())
}

async fn players(
    State(state): State<AppState>,
    _operator: Operator,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, ApiError> {
    let body = db::search_players(
        &state.pool,
        query.q.as_deref().unwrap_or(""),
        query.sort.as_deref().unwrap_or("created_at"),
        query.desc.unwrap_or(true),
        limit_of(query.limit),
        offset_of(query.offset),
    )
    .await?;
    Ok(Json(body))
}

async fn player(
    State(state): State<AppState>,
    _operator: Operator,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(db::player(&state.pool, id).await?))
}

async fn player_ledger(
    State(state): State<AppState>,
    _operator: Operator,
    Path(id): Path<Uuid>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, ApiError> {
    let account = query.account.unwrap_or_else(|| format!("player:{id}"));
    Ok(Json(
        db::ledger_page(
            &state.pool,
            Some(&account),
            query.plot_id.as_deref(),
            query.kind.as_deref(),
            limit_of(query.limit),
            offset_of(query.offset),
        )
        .await?,
    ))
}

async fn plot(
    State(state): State<AppState>,
    _operator: Operator,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(db::plot(&state.pool, &id).await?))
}

async fn businesses(
    State(state): State<AppState>,
    _operator: Operator,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        db::list_businesses(
            &state.pool,
            query.city_id,
            query.category.as_deref(),
            limit_of(query.limit),
            offset_of(query.offset),
        )
        .await?,
    ))
}

async fn business(
    State(state): State<AppState>,
    _operator: Operator,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(db::business(&state.pool, id).await?))
}

async fn cities(
    State(state): State<AppState>,
    _operator: Operator,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(db::list_cities(&state.pool).await?))
}

async fn city(
    State(state): State<AppState>,
    _operator: Operator,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let mut body = db::city(&state.pool, id).await?;
    if let Some(object) = body.as_object_mut() {
        object.insert(
            String::from("grafana"),
            json!(format!("/admin/grafana/d/city/city?var-city={id}")),
        );
    }
    Ok(Json(body))
}

async fn city_hourly(
    State(state): State<AppState>,
    _operator: Operator,
    Path(id): Path<i64>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        db::city_hourly(&state.pool, id, limit_of(query.limit)).await?,
    ))
}

async fn tick(
    State(state): State<AppState>,
    _operator: Operator,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, ApiError> {
    let mut body = db::tick_runs(
        &state.pool,
        query.status.as_deref(),
        limit_of(query.limit),
        offset_of(query.offset),
    )
    .await?;
    if let Some(object) = body.as_object_mut() {
        object.insert(
            String::from("paused"),
            json!(ops::tick_paused(&state).await),
        );
        object.insert(
            String::from("queue_depth"),
            json!(ops::tick_queue_depth(&state).await),
        );
        object.insert(String::from("game_time"), json!(state.clock.now()));
    }
    Ok(Json(body))
}

async fn config(
    State(state): State<AppState>,
    _operator: Operator,
) -> Result<Json<Value>, ApiError> {
    let bundle = ops::load_bundle(&state).await?;
    let pretty = bundle
        .to_merged_pretty()
        .map_err(|_| ApiError::validation("bundle"))?;
    Ok(Json(json!({
        "version": bundle.version,
        "effective_at": bundle.effective_at,
        "pretty": pretty,
        "flags": ops::flag_list(&bundle),
        "system_messages": ops::system_keys(Some(&bundle)),
        "edit": "Full config edits stay in git and configctl. This screen publishes rollbacks and feature flags only.",
    })))
}

async fn config_history(
    State(state): State<AppState>,
    _operator: Operator,
) -> Result<Json<Value>, ApiError> {
    let versions = ops::bundle_history(&state).await?;
    let mut items = Vec::new();
    for version in versions {
        let stamp = ops::archived_bundle(&state, version)
            .await
            .ok()
            .map(|bundle| bundle.effective_at);
        items.push(json!({"version": version, "effective_at": stamp}));
    }
    Ok(Json(json!({"items": items})))
}

async fn config_diff(
    State(state): State<AppState>,
    _operator: Operator,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, ApiError> {
    let left = ops::archived_bundle(&state, query.a.unwrap_or(0)).await?;
    let right = ops::archived_bundle(&state, query.b.unwrap_or(0)).await?;
    let lines = ops::diff_bundles(&left, &right)?;
    Ok(Json(json!({"lines": lines})))
}

async fn config_scheduled(
    State(state): State<AppState>,
    _operator: Operator,
) -> Result<Json<Value>, ApiError> {
    let now = Utc::now();
    let mut items = Vec::new();
    if let Ok(current) = ops::load_bundle(&state).await
        && current.effective_at > now
    {
        items.push(json!({"version": current.version, "effective_at": current.effective_at, "source": "live"}));
    }
    if let Ok(versions) = ops::bundle_history(&state).await {
        for version in versions {
            if let Ok(bundle) = ops::archived_bundle(&state, version).await
                && bundle.effective_at > now
            {
                items.push(json!({"version": version, "effective_at": bundle.effective_at, "source": "archive"}));
            }
        }
    }
    Ok(Json(json!({"items": items})))
}

async fn reality(
    State(state): State<AppState>,
    _operator: Operator,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(db::reality_index(&state.pool).await?))
}

async fn reality_country(
    State(state): State<AppState>,
    _operator: Operator,
    Path(country): Path<String>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(db::reality_country(&state.pool, &country).await?))
}

async fn hazards(
    State(state): State<AppState>,
    _operator: Operator,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, ApiError> {
    let mut body = db::hazards(&state.pool, limit_of(query.limit), offset_of(query.offset)).await?;
    let enabled = ops::load_bundle(&state)
        .await
        .is_ok_and(|bundle| bundle.features.flags.admin_test_hazards);
    if let Some(object) = body.as_object_mut() {
        object.insert(String::from("test_hazards"), json!(enabled));
    }
    Ok(Json(body))
}

async fn pipelines(
    State(state): State<AppState>,
    _operator: Operator,
) -> Result<Json<Value>, ApiError> {
    let mut body = db::pipeline_status(&state.pool).await?;
    if let Some(object) = body.as_object_mut() {
        object.insert(String::from("weather"), ops::weather_manifest(&state).await);
        object.insert(String::from("tiles"), ops::tiles_manifest(&state).await);
        object.insert(
            String::from("commands"),
            json!({
                "local": "make world",
                "kubernetes": ["Job registry-import", "Job mapbuild"],
            }),
        );
    }
    Ok(Json(body))
}

async fn audit(
    State(state): State<AppState>,
    _operator: Operator,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        db::audit_search(
            &state.pool,
            query.admin.as_deref(),
            query.action.as_deref(),
            query.target.as_deref(),
            query.sort.as_deref().unwrap_or("at"),
            query.desc.unwrap_or(true),
            limit_of(query.limit),
            offset_of(query.offset),
        )
        .await?,
    ))
}

async fn audit_one(
    State(state): State<AppState>,
    _operator: Operator,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(db::audit_one(&state.pool, id).await?))
}

async fn audit_csv(
    State(state): State<AppState>,
    _operator: Operator,
    Query(query): Query<PageQuery>,
) -> Result<impl axum::response::IntoResponse, ApiError> {
    let csv = db::audit_csv(
        &state.pool,
        query.admin.as_deref(),
        query.action.as_deref(),
        query.target.as_deref(),
    )
    .await?;
    Ok((
        [(axum::http::header::CONTENT_TYPE, "text/csv; charset=utf-8")],
        csv,
    ))
}
