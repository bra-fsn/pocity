//! `GET /notifications` and `POST /notifications/read`.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::ApiError;
use crate::extract::{IdempotencyKey, Session, ValidJson};
use crate::state::AppState;
use crate::store::notifications;

/// Most notifications one request returns.
const MAX_LISTED: i64 = 500;

pub(crate) fn router() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/notifications", axum::routing::get(list))
        .route("/notifications/read", axum::routing::post(mark_read))
}

#[derive(Debug, Deserialize)]
struct SinceQuery {
    #[serde(default)]
    since: Option<DateTime<Utc>>,
}

async fn list(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<SinceQuery>,
) -> Result<Json<Value>, ApiError> {
    let account = session.account_id;
    let since = query.since;
    let rows = state
        .db
        .with_conn(async |tx| notifications::list(tx, account, since, MAX_LISTED).await)
        .await?;
    let body: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "id": row.id,
                "kind": row.kind,
                "payload": row.payload,
                "created_at": row.created_at,
                "read_at": row.read_at,
            })
        })
        .collect();
    Ok(Json(Value::Array(body)))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadBody {
    ids: Vec<Uuid>,
}

async fn mark_read(
    State(state): State<AppState>,
    session: Session,
    _idem: IdempotencyKey,
    ValidJson(body): ValidJson<ReadBody>,
) -> Result<StatusCode, ApiError> {
    let account = session.account_id;
    let ids = body.ids;
    let now = state.now();
    state
        .db
        .with_conn(async |tx| notifications::mark_many_read(tx, account, &ids, now).await)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
