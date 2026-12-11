//! Idempotency for mutations outside `/auth/*`.
//!
//! A repeat of the same key and account replays the stored status and body.
//! Responses at 500 and above are not stored, unless the request already
//! committed money (then a plain success is). A claim is taken over only when
//! its attempt is gone (its advisory lock is free), never by age. A request
//! that fails with a database conflict runs again, up to three tries.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use http_body_util::BodyExt;
use sha2::{Digest, Sha256};
use terra_core::domain::AccountId;
use terra_db::idempotency::{self, AttemptGuard, Begin};

use crate::auth;
use crate::error::{ApiError, RetryableConflict};
use crate::extract::{self};
use crate::middleware::csrf::is_mutation;
use crate::state::AppState;

/// Biggest request body the layer will buffer to hash it.
const MAX_BODY: usize = 1024 * 1024;
/// Tries a request gets when the database reports a conflict.
const CONFLICT_TRIES: u32 = 3;

pub(crate) async fn layer(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    if !is_mutation(request.method()) || request.uri().path().contains("/auth/") {
        return Ok(next.run(request).await);
    }
    let token = auth::cookie_token(request.headers()).ok_or(ApiError::Unauthorized)?;
    let claims = auth::verify(&state.settings.jwt_secret, token)?;
    let (ver, suspended) = extract::session_flags(&state, claims.account_id).await?;
    if suspended {
        return Err(ApiError::AccountSuspended);
    }
    if ver != claims.ver {
        return Err(ApiError::Unauthorized);
    }
    let key = extract::parse_key(request.headers())?;
    let account = AccountId::from_uuid(claims.account_id);
    let endpoint = format!(
        "{} {}",
        request.method(),
        request
            .extensions()
            .get::<axum::extract::MatchedPath>()
            .map_or(request.uri().path(), axum::extract::MatchedPath::as_str)
    );
    let (mut parts, body) = request.into_parts();
    let bytes = axum::body::to_bytes(body, MAX_BODY)
        .await
        .map_err(|_| ApiError::validation("body"))?;
    let hash = request_hash(&parts, &bytes);
    let guard = state.db.attempt_lock(account, key.0).await?;
    let begun = claim(&state, key.0, account, &endpoint, &hash, &guard).await;
    let begun = match begun {
        Ok(begun) => begun,
        Err(err) => {
            guard.release().await;
            return Err(err);
        }
    };
    match begun {
        Begin::Started => {}
        Begin::Replay { status, response } => {
            guard.release().await;
            return Ok(replay(status, &response));
        }
        Begin::InProgress => {
            guard.release().await;
            return Err(ApiError::RequestInProgress);
        }
        Begin::Mismatch => {
            guard.release().await;
            return Err(ApiError::IdempotencyMismatch);
        }
    }
    parts
        .extensions
        .insert(extract::IdempotencyKey(extract::ledger_base_key(
            account, key.0,
        )));
    let committed = Arc::new(AtomicBool::new(false));
    let response = terra_db::watch_ledger_commits(
        Arc::clone(&committed),
        retry_conflicts(&parts, &bytes, &next),
    )
    .await;
    let attempt = guard.token();
    let result = settle(&state, key.0, account, attempt, response, &committed).await;
    guard.release().await;
    Ok(result)
}

async fn claim(
    state: &AppState,
    key: uuid::Uuid,
    account: AccountId,
    endpoint: &str,
    hash: &[u8],
    guard: &AttemptGuard,
) -> Result<Begin, ApiError> {
    let mut tx = state.db.tx().await?;
    let begun = idempotency::begin(&mut tx, key, account, endpoint, hash, guard).await?;
    tx.commit().await?;
    Ok(begun)
}

/// Runs the handler, again when it fails with a database conflict (deadlock,
/// lock timeout): that transaction was rolled back, so nothing it did is left
/// behind and the same request may run again.
async fn retry_conflicts(
    parts: &axum::http::request::Parts,
    bytes: &Bytes,
    next: &Next,
) -> Response {
    retry_on_conflict(CONFLICT_TRIES, || async {
        next.clone().run(rebuild(parts, bytes)).await
    })
    .await
}

/// The retry loop: `run` again while it answers with a retryable conflict.
async fn retry_on_conflict<F, Fut>(tries: u32, mut run: F) -> Response
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Response>,
{
    let mut attempt = 1_u32;
    loop {
        let response = run().await;
        if attempt >= tries || response.extensions().get::<RetryableConflict>().is_none() {
            return response;
        }
        metrics::counter!("terra_api_conflict_retries_total").increment(1);
        tracing::debug!(attempt, "retrying a request after a database conflict");
        tokio::time::sleep(std::time::Duration::from_millis(15 * u64::from(attempt))).await;
        attempt += 1;
    }
}

fn rebuild(parts: &axum::http::request::Parts, bytes: &Bytes) -> Request {
    let mut request = Request::new(Body::from(bytes.clone()));
    *request.method_mut() = parts.method.clone();
    *request.uri_mut() = parts.uri.clone();
    *request.version_mut() = parts.version;
    *request.headers_mut() = parts.headers.clone();
    *request.extensions_mut() = parts.extensions.clone();
    request
}

/// Stores the outcome under the claim, or releases the claim.
///
/// A 5xx normally releases it so the client can retry. When the handler's
/// transaction already committed money, though, a retry would act on the new
/// state and answer with a misleading error, so the claim is kept and a plain
/// success is stored instead (the view that failed can be fetched again).
async fn settle(
    state: &AppState,
    key: uuid::Uuid,
    account: AccountId,
    attempt: uuid::Uuid,
    response: Response,
    committed: &AtomicBool,
) -> Response {
    let mut response = response;
    if response.status().as_u16() >= 500 {
        if committed.load(Ordering::SeqCst) {
            tracing::warn!("the request committed but its response failed; storing a success");
            response = committed_success();
        } else {
            release(state, key, account, attempt).await;
            return response;
        }
    }
    let (parts, body) = response.into_parts();
    let bytes = match body.collect().await {
        Ok(collected) => collected.to_bytes(),
        Err(err) => {
            tracing::warn!(error = %err, "idempotency body");
            release(state, key, account, attempt).await;
            return Response::from_parts(parts, Body::empty());
        }
    };
    let stored = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
    };
    let code = i16::try_from(parts.status.as_u16()).unwrap_or(i16::MAX);
    match store_response(state, key, account, attempt, code, &stored).await {
        Ok(true) => {}
        Ok(false) => tracing::warn!("idempotency claim was no longer ours; response not stored"),
        Err(err) => tracing::warn!(error = %err, "idempotency store"),
    }
    Response::from_parts(parts, Body::from(bytes))
}

/// The success a request gets when it committed but could not render its view.
fn committed_success() -> Response {
    let body = serde_json::json!({ "ok": true, "committed": true });
    Response::builder()
        .status(axum::http::StatusCode::OK)
        .header(
            axum::http::header::CONTENT_TYPE,
            axum::http::HeaderValue::from_static("application/json"),
        )
        .body(Body::from(body.to_string()))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

/// sha-256 over method, path with query, and body: what a key is bound to.
fn request_hash(parts: &axum::http::request::Parts, body: &[u8]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(parts.method.as_str().as_bytes());
    hasher.update([0]);
    let target = parts
        .uri
        .path_and_query()
        .map_or_else(|| parts.uri.path(), axum::http::uri::PathAndQuery::as_str);
    hasher.update(target.as_bytes());
    hasher.update([0]);
    hasher.update(body);
    hasher.finalize().to_vec()
}

async fn store_response(
    state: &AppState,
    key: uuid::Uuid,
    account: AccountId,
    attempt: uuid::Uuid,
    status: i16,
    body: &serde_json::Value,
) -> Result<bool, terra_db::DbError> {
    let mut tx = state.db.tx().await?;
    let stored = idempotency::finish(&mut tx, key, account, attempt, status, body).await?;
    tx.commit().await?;
    Ok(stored)
}

/// Drops the claim so the client can retry after a server error.
async fn release(state: &AppState, key: uuid::Uuid, account: AccountId, attempt: uuid::Uuid) {
    let result = async {
        let mut tx = state.db.tx().await?;
        idempotency::abandon(&mut tx, key, account, attempt).await?;
        tx.commit().await
    }
    .await;
    if let Err(err) = result {
        tracing::warn!(error = %err, "idempotency release");
    }
}

fn replay(status: i16, body: &serde_json::Value) -> Response {
    let code = u16::try_from(status).unwrap_or(200);
    let status = axum::http::StatusCode::from_u16(code).unwrap_or(axum::http::StatusCode::OK);
    if body.is_null() {
        return Response::builder()
            .status(status)
            .body(Body::empty())
            .unwrap_or_else(|_| Response::new(Body::empty()));
    }
    let payload = serde_json::to_vec(&body).unwrap_or_default();
    Response::builder()
        .status(status)
        .header(
            axum::http::header::CONTENT_TYPE,
            axum::http::HeaderValue::from_static("application/json"),
        )
        .body(Body::from(payload))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use axum::response::IntoResponse;

    use super::*;

    #[tokio::test]
    async fn a_deadlock_is_retried_until_the_request_goes_through() {
        let calls = AtomicU32::new(0);
        // `DbError::Conflict` is what SQLSTATE 40P01 (and 55P03) classify to.
        let response = retry_on_conflict(3, || async {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            if n < 2 {
                ApiError::from(terra_db::DbError::Conflict).into_response()
            } else {
                axum::http::StatusCode::OK.into_response()
            }
        })
        .await;
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn a_conflict_that_keeps_happening_is_given_back_after_three_tries() {
        let calls = AtomicU32::new(0);
        let response = retry_on_conflict(3, || async {
            calls.fetch_add(1, Ordering::SeqCst);
            ApiError::from(terra_db::DbError::Conflict).into_response()
        })
        .await;
        assert_eq!(response.status(), axum::http::StatusCode::CONFLICT);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn other_answers_are_not_retried() {
        let calls = AtomicU32::new(0);
        // A business `conflict` (already owned, a lost race the flow decided)
        // is not a rolled-back transaction: it carries no retry marker.
        let response = retry_on_conflict(3, || async {
            calls.fetch_add(1, Ordering::SeqCst);
            ApiError::AlreadyOwned.into_response()
        })
        .await;
        assert_eq!(response.status(), axum::http::StatusCode::CONFLICT);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    /// A claim the request holds, an account that exists, a stored row.
    async fn claimed(state: &AppState) -> (uuid::Uuid, AccountId, AttemptGuard) {
        let account = AccountId::from_uuid(uuid::Uuid::now_v7());
        let mut tx = state.db.tx().await.unwrap();
        terra_db::accounts::create_account(
            &mut tx,
            account,
            &format!("{account}@idem.test"),
            "idem",
            "en",
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let key = uuid::Uuid::now_v7();
        let guard = state.db.attempt_lock(account, key).await.unwrap();
        let begun = claim(state, key, account, "POST /x", &[1; 32], &guard)
            .await
            .unwrap();
        assert_eq!(begun, Begin::Started);
        (key, account, guard)
    }

    async fn stored(
        state: &AppState,
        key: uuid::Uuid,
        account: AccountId,
    ) -> Option<(i16, serde_json::Value)> {
        let mut tx = state.db.tx().await.unwrap();
        idempotency::get(&mut tx, key, account)
            .await
            .unwrap()
            .map(|row| (row.status, row.response))
    }

    #[tokio::test]
    #[ignore = "needs the compose database"]
    async fn a_committed_request_with_a_failing_view_stores_a_success() {
        let (state, _mail) = crate::tests::state();
        let (key, account, owner) = claimed(&state).await;
        let committed = AtomicBool::new(true);
        let response = settle(
            &state,
            key,
            account,
            owner.token(),
            ApiError::internal("the view failed").into_response(),
            &committed,
        )
        .await;
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let (status, body) = stored(&state, key, account).await.expect("stored");
        assert_eq!(status, 200);
        assert_eq!(body["committed"], serde_json::json!(true));
        owner.release().await;
    }

    #[tokio::test]
    #[ignore = "needs the compose database"]
    async fn a_failed_request_that_committed_nothing_releases_its_claim() {
        let (state, _mail) = crate::tests::state();
        let (key, account, owner) = claimed(&state).await;
        let committed = AtomicBool::new(false);
        let response = settle(
            &state,
            key,
            account,
            owner.token(),
            ApiError::internal("boom").into_response(),
            &committed,
        )
        .await;
        assert_eq!(
            response.status(),
            axum::http::StatusCode::INTERNAL_SERVER_ERROR
        );
        assert!(stored(&state, key, account).await.is_none());
        owner.release().await;
        // The claim is gone: a retry starts fresh.
        let guard = state.db.attempt_lock(account, key).await.unwrap();
        assert!(guard.held());
        let begun = claim(&state, key, account, "POST /x", &[1; 32], &guard)
            .await
            .unwrap();
        assert_eq!(begun, Begin::Started);
        guard.release().await;
    }
}
