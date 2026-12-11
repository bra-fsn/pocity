//! Avatar and bond routes.
//!
//! - `GET /avatar`
//! - `PATCH /avatar`
//! - `POST /avatar/nudge`
//! - `POST /avatar/travel/quote`
//! - `POST /avatar/travel`
//! - `POST /avatar/training`
//! - `GET /avatar/choices`
//! - `POST /avatar/choices/{slot}`
//! - `GET /avatar/diary`
//! - `GET /avatar/places`
//! - `GET /avatar/passport`
//! - `GET /avatar/friends`
//! - `POST /avatar/quit`

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::Value;

use crate::avatar::{self};
use crate::business::model;
use crate::error::ApiError;
use crate::extract::{IdempotencyKey, Session, ValidJson};
use crate::state::AppState;

/// Avatar routes. Paths are relative to `/api/v1`.
pub fn router() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/avatar", axum::routing::get(get).patch(patch))
        .route("/avatar/nudge", axum::routing::post(nudge))
        .route("/avatar/travel/quote", axum::routing::post(quote))
        .route("/avatar/travel", axum::routing::post(travel))
        .route("/avatar/training", axum::routing::post(train))
        .route("/avatar/choices", axum::routing::get(choices))
        .route("/avatar/choices/{slot}", axum::routing::post(choose))
        .route("/avatar/diary", axum::routing::get(diary))
        .route("/avatar/places", axum::routing::get(places))
        .route("/avatar/passport", axum::routing::get(passport))
        .route("/avatar/friends", axum::routing::get(friends))
        .route("/avatar/quit", axum::routing::post(quit))
}

async fn get(State(state): State<AppState>, session: Session) -> Result<Json<Value>, ApiError> {
    Ok(Json(avatar::get_avatar(&state, session.account_id).await?))
}

async fn patch(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<model::PatchAvatarRequest>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        avatar::patch_avatar(&state, session.account_id, idem.0, body).await?,
    ))
}

async fn nudge(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<model::NudgeRequest>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        avatar::nudge(&state, session.account_id, idem.0, body).await?,
    ))
}

async fn quote(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<model::TravelRequest>,
) -> Result<Json<Vec<model::QuoteOut>>, ApiError> {
    let _ = idem;
    Ok(Json(
        avatar::travel_quote(&state, session.account_id, body).await?,
    ))
}

async fn travel(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<model::TravelRequest>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        avatar::travel(&state, session.account_id, idem.0, body).await?,
    ))
}

async fn train(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<model::TrainingRequest>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        avatar::train(&state, session.account_id, idem.0, body).await?,
    ))
}

async fn choices(
    State(state): State<AppState>,
    session: Session,
) -> Result<Json<Vec<model::SlotOut>>, ApiError> {
    Ok(Json(avatar::choices(&state, session.account_id).await?))
}

async fn choose(
    State(state): State<AppState>,
    session: Session,
    Path(slot): Path<String>,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<model::ChooseRequest>,
) -> Result<Json<model::ChosenOut>, ApiError> {
    Ok(Json(
        avatar::choose(&state, session.account_id, idem.0, &slot, &body.option_id).await?,
    ))
}

#[derive(Debug, Deserialize)]
struct DaysQuery {
    days: Option<u32>,
}

async fn diary(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<DaysQuery>,
) -> Result<Json<Vec<model::DiaryDay>>, ApiError> {
    Ok(Json(
        avatar::diary(&state, session.account_id, query.days).await?,
    ))
}

async fn places(
    State(state): State<AppState>,
    session: Session,
) -> Result<Json<Vec<model::PlaceOut>>, ApiError> {
    Ok(Json(avatar::places(&state, session.account_id).await?))
}

#[derive(Debug, Deserialize)]
struct CityQuery {
    city_id: Option<i64>,
}

async fn passport(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<CityQuery>,
) -> Result<Json<model::PassportOut>, ApiError> {
    Ok(Json(
        avatar::passport(&state, session.account_id, query.city_id).await?,
    ))
}

async fn friends(
    State(state): State<AppState>,
    session: Session,
) -> Result<Json<Vec<model::FriendOut>>, ApiError> {
    Ok(Json(avatar::friends(&state, session.account_id).await?))
}

async fn quit(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
) -> Result<StatusCode, ApiError> {
    avatar::quit(&state, session.account_id, idem.0).await?;
    Ok(StatusCode::NO_CONTENT)
}
