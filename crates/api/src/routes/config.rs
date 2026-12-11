//! `GET /config/public`, `GET /professions`, `GET /names`.

use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::ApiError;
use crate::state::AppState;
use crate::store;
use crate::views;

pub(crate) fn router() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/config/public", axum::routing::get(public_config))
        .route("/professions", axum::routing::get(professions))
        .route("/names", axum::routing::get(names))
}

async fn public_config(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let mut body = serde_json::to_value(state.config.current().bundle().public_view())
        .map_err(ApiError::internal)?;
    if let Some(map) = body.as_object_mut() {
        map.insert(
            "business_url".to_owned(),
            Value::String(state.settings.business_url.clone()),
        );
    }
    Ok(Json(body))
}

#[derive(Debug, Deserialize)]
struct CityQuery {
    city_id: i64,
}

async fn professions(
    State(state): State<AppState>,
    Query(query): Query<CityQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    let city_id = terra_core::domain::CityId::new(query.city_id);
    let city = state
        .db
        .with_conn(async |tx| store::registry::city(tx, city_id).await)
        .await?
        .ok_or(ApiError::NotFound)?;
    views::ensure_city(&state, &city).await?;
    let stored = state
        .db
        .with_conn(async |tx| store::cities::state(tx, city_id).await)
        .await?;
    let wage_index = stored.as_ref().map_or(1.0, |row| row.wage_index);
    let reality = views::reality_for(&state, city.country.trim()).await;
    let config = state.config.current();
    let mut out = Vec::new();
    for profession in &config.bundle().professions.list {
        let hint = views::wage_hint(&state, &profession.major, &reality, wage_index)?;
        out.push(json!({
            "id": profession.id,
            "isco": profession.isco,
            "education": profession.education,
            "wage_per_hour_hint": hint,
            "workplaces": profession.workplaces,
        }));
    }
    Ok(Json(out))
}

#[derive(Debug, Deserialize)]
struct LocaleQuery {
    locale: String,
}

async fn names(
    State(state): State<AppState>,
    Query(query): Query<LocaleQuery>,
) -> Result<Json<Value>, ApiError> {
    let bundle = state.config.current();
    let names = &bundle.bundle().names;
    let words = names
        .words
        .get(&query.locale)
        .ok_or_else(|| ApiError::validation("locale"))?;
    Ok(Json(json!({
        "locale": query.locale,
        "display": names.display,
        "business": names.business,
        "words": words,
    })))
}
