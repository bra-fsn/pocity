//! Civic HTTP routes.
//!
//! `GET` is open so a spectator can read the council, proposals, and the
//! election. Mutations require a session. T11 mounts this router under
//! `/api/v1`.

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use serde::Deserialize;
use serde_json::Value;
use terra_core::domain::{AccountId, CityId, ProposalId};

use axum::Json;

use crate::civic;
use crate::error::ApiError;
use crate::extract::{MaybeSession, Session, ValidJson};
use crate::state::AppState;

/// Routes owned by the civic task.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/city/{id}/council", get(council))
        .route(
            "/city/{id}/proposals",
            get(list_proposals).post(create_proposal),
        )
        .route("/proposals/{id}/vote", post(vote))
        .route("/city/{id}/election", get(election))
        .route("/city/{id}/election/candidacy", post(candidacy))
        .route("/city/{id}/election/ballot", post(ballot))
}

#[derive(Debug, Deserialize)]
struct StatusQuery {
    status: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposeBody {
    lever: String,
    value: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VoteBody {
    yes: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BallotBody {
    candidate: AccountId,
}

async fn council(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<civic::CouncilView>, ApiError> {
    let city = parse_city(&id)?;
    Ok(Json(civic::council(&state, city).await?))
}

async fn list_proposals(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<StatusQuery>,
    session: MaybeSession,
) -> Result<Json<Vec<civic::ProposalView>>, ApiError> {
    let city = parse_city(&id)?;
    let rows = civic::proposals(&state, city, query.status.as_deref(), session.account_id).await?;
    Ok(Json(rows))
}

async fn create_proposal(
    State(state): State<AppState>,
    Path(id): Path<String>,
    session: Session,
    ValidJson(body): ValidJson<ProposeBody>,
) -> Result<Json<civic::ProposalView>, ApiError> {
    let city = parse_city(&id)?;
    let view = civic::propose(&state, city, session.account_id, &body.lever, body.value).await?;
    Ok(Json(view))
}

async fn vote(
    State(state): State<AppState>,
    Path(id): Path<String>,
    session: Session,
    ValidJson(body): ValidJson<VoteBody>,
) -> Result<Json<civic::ProposalView>, ApiError> {
    let proposal = id.parse::<ProposalId>().map_err(|_| invalid("id"))?;
    Ok(Json(
        civic::vote(&state, proposal, session.account_id, body.yes).await?,
    ))
}

async fn election(
    State(state): State<AppState>,
    Path(id): Path<String>,
    session: MaybeSession,
) -> Result<Json<Option<civic::ElectionView>>, ApiError> {
    let city = parse_city(&id)?;
    Ok(Json(
        civic::election(&state, city, session.account_id).await?,
    ))
}

async fn candidacy(
    State(state): State<AppState>,
    Path(id): Path<String>,
    session: Session,
) -> Result<StatusCode, ApiError> {
    let city = parse_city(&id)?;
    civic::declare_candidacy(&state, city, session.account_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn ballot(
    State(state): State<AppState>,
    Path(id): Path<String>,
    session: Session,
    ValidJson(body): ValidJson<BallotBody>,
) -> Result<StatusCode, ApiError> {
    let city = parse_city(&id)?;
    civic::cast_ballot(&state, city, session.account_id, body.candidate).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn parse_city(id: &str) -> Result<CityId, ApiError> {
    id.parse::<CityId>().map_err(|_| invalid("id"))
}

fn invalid(field: &str) -> ApiError {
    ApiError::Validation {
        field: field.to_owned(),
    }
}
