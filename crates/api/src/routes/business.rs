//! Business routes.
//!
//! - `POST /business`
//! - `GET /business/{id}`
//! - `PATCH /business/{id}`
//! - `POST /business/{id}/close`
//! - `POST /business/{id}/hire`
//! - `POST /business/{id}/fire`

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use terra_core::domain::BusinessId;
use uuid::Uuid;

use crate::business::{self, model};
use crate::error::ApiError;
use crate::extract::{IdempotencyKey, Session, ValidJson};
use crate::state::AppState;

/// Business routes. Paths are relative to `/api/v1`.
pub fn router() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/business", axum::routing::post(open))
        .route("/business/{id}", axum::routing::get(get).patch(patch))
        .route("/business/{id}/close", axum::routing::post(close))
        .route("/business/{id}/hire", axum::routing::post(hire))
        .route("/business/{id}/fire", axum::routing::post(fire))
}

async fn open(
    State(state): State<AppState>,
    session: Session,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<model::OpenRequest>,
) -> Result<Json<model::BusinessOut>, ApiError> {
    Ok(Json(
        business::open_business(&state, session.account_id, idem.0, body).await?,
    ))
}

async fn get(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<model::BusinessOut>, ApiError> {
    Ok(Json(
        business::get_business(&state, session.account_id, BusinessId::from_uuid(id)).await?,
    ))
}

async fn patch(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<model::PatchBusinessRequest>,
) -> Result<Json<model::BusinessOut>, ApiError> {
    Ok(Json(
        business::patch_business(
            &state,
            session.account_id,
            BusinessId::from_uuid(id),
            idem.0,
            body,
        )
        .await?,
    ))
}

async fn close(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    idem: IdempotencyKey,
) -> Result<StatusCode, ApiError> {
    business::close_business(
        &state,
        session.account_id,
        BusinessId::from_uuid(id),
        idem.0,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn hire(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<model::HireRequest>,
) -> Result<StatusCode, ApiError> {
    business::hire(
        &state,
        session.account_id,
        BusinessId::from_uuid(id),
        idem.0,
        body,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn fire(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    idem: IdempotencyKey,
    ValidJson(body): ValidJson<model::FireRequest>,
) -> Result<StatusCode, ApiError> {
    business::fire(
        &state,
        session.account_id,
        BusinessId::from_uuid(id),
        idem.0,
        body,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
