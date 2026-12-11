//! Public world routes.
//!
//! `GET /world/plot-at`, `GET /world/plot/{plot_id}`, `GET /world/city-at`,
//! `GET /world/city/{city_id}`, `GET /world/search`.

use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::ApiError;
use crate::state::AppState;
use crate::views;

pub(crate) fn router() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/world/plot-at", axum::routing::get(plot_at))
        .route("/world/plot/{plot_id}", axum::routing::get(plot))
        .route("/world/city-at", axum::routing::get(city_at))
        .route("/world/city/{city_id}", axum::routing::get(city))
        .route("/world/search", axum::routing::get(search))
}

#[derive(Debug, Deserialize)]
struct LonLatQuery {
    lon: f64,
    lat: f64,
}

fn check_point(lon: f64, lat: f64) -> Result<(), ApiError> {
    if !lon.is_finite() || !(-180.0..=180.0).contains(&lon) {
        return Err(ApiError::validation("lon"));
    }
    if !lat.is_finite() || !(-90.0..=90.0).contains(&lat) {
        return Err(ApiError::validation("lat"));
    }
    Ok(())
}

async fn plot_at(
    State(state): State<AppState>,
    Query(query): Query<LonLatQuery>,
) -> Result<Json<Value>, ApiError> {
    check_point(query.lon, query.lat)?;
    Ok(Json(views::plot_at(&state, query.lon, query.lat).await?))
}

async fn plot(
    State(state): State<AppState>,
    Path(plot_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if terra_core::domain::PlotId::new(&plot_id).is_err() {
        return Err(ApiError::validation("plot_id"));
    }
    Ok(Json(views::plot_view(&state, &plot_id).await?))
}

async fn city_at(
    State(state): State<AppState>,
    Query(query): Query<LonLatQuery>,
) -> Result<Json<Value>, ApiError> {
    check_point(query.lon, query.lat)?;
    Ok(Json(views::city_at(&state, query.lon, query.lat).await?))
}

async fn city(
    State(state): State<AppState>,
    Path(city_id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(views::city_view(&state, city_id).await?))
}

#[derive(Debug, Deserialize)]
struct SearchQuery {
    q: String,
    #[serde(default = "default_lang")]
    lang: String,
}

fn default_lang() -> String {
    String::from("en")
}

async fn search(
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<Value>, ApiError> {
    let q = query.q.trim();
    if q.is_empty() || q.len() > 200 {
        return Err(ApiError::validation("q"));
    }
    let lang = query.lang.trim();
    if lang.is_empty() || lang.len() > 12 {
        return Err(ApiError::validation("lang"));
    }
    if let Some(hit) = state.search.get(q, lang) {
        return Ok(Json(hit));
    }
    let hits = geocode(&state, q, lang).await?;
    state.search.insert(q, lang, hits.clone());
    Ok(Json(hits))
}

async fn geocode(state: &AppState, q: &str, lang: &str) -> Result<Value, ApiError> {
    let base = state.settings.geocoder_url.trim_end_matches('/');
    let root = if base.ends_with("/api") {
        base.to_owned()
    } else {
        format!("{base}/api")
    };
    let mut url = reqwest::Url::parse(&format!("{root}/")).map_err(ApiError::internal)?;
    url.query_pairs_mut()
        .append_pair("q", q)
        .append_pair("lang", lang);
    let response = state
        .http
        .get(url)
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .map_err(ApiError::internal)?;
    if !response.status().is_success() {
        return Err(ApiError::internal(format!(
            "geocoder status {}",
            response.status()
        )));
    }
    let body: Value = response.json().await.map_err(ApiError::internal)?;
    let mut hits = Vec::new();
    if let Some(features) = body.get("features").and_then(Value::as_array) {
        for feature in features.iter().take(10) {
            let Some(coords) = feature
                .pointer("/geometry/coordinates")
                .and_then(Value::as_array)
            else {
                continue;
            };
            let Some(lon) = coords.first().and_then(Value::as_f64) else {
                continue;
            };
            let Some(lat) = coords.get(1).and_then(Value::as_f64) else {
                continue;
            };
            let props = feature.get("properties");
            let name = props
                .and_then(|value| value.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if name.is_empty() {
                continue;
            }
            let kind = props
                .and_then(|value| value.get("osm_value").or_else(|| value.get("type")))
                .and_then(Value::as_str);
            let city = props
                .and_then(|value| value.get("city"))
                .and_then(Value::as_str);
            hits.push(json!({
                "name": name,
                "lon": lon,
                "lat": lat,
                "kind": kind,
                "city": city,
            }));
        }
    }
    Ok(Value::Array(hits))
}
