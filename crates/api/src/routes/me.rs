//! `GET /me`, `POST /onboarding`, `GET /me/away-summary`, `POST /me/return`.

use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::Value;

use crate::error::ApiError;
use crate::extract::{IdempotencyKey, Session, ValidJson};
use crate::onboarding::{self, OnboardingRequest};
use crate::state::AppState;
use crate::views;

pub(crate) fn router() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/me", axum::routing::get(me))
        .route("/onboarding", axum::routing::post(onboarding))
        .route("/me/away-summary", axum::routing::get(away))
        .route("/me/return", axum::routing::post(finish_return))
}

async fn me(State(state): State<AppState>, session: Session) -> Result<Json<Value>, ApiError> {
    Ok(Json(views::me_view(&state, session.account_id).await?))
}

async fn onboarding(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<OnboardingRequest>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        onboarding::run(&state, session.account_id, body, idem.0).await?,
    ))
}

async fn away(State(state): State<AppState>, session: Session) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        views::away_summary_view(&state, session.account_id).await?,
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReturnBody {
    choice: String,
}

async fn finish_return(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<ReturnBody>,
) -> Result<Json<Value>, ApiError> {
    onboarding::finish_return(&state, session.account_id, &body.choice, idem.0).await?;
    Ok(Json(views::me_view(&state, session.account_id).await?))
}
