//! Request extractors: session, optional session, idempotency key, JSON.

pub use axum::Json;
use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::auth::{self, SessionToken};
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::accounts;

/// An authenticated account whose session version matches and which is not suspended.
#[derive(Debug, Clone, Copy)]
pub struct Session {
    /// Account id.
    pub account_id: terra_core::domain::AccountId,
    /// Session version from the token.
    pub ver: i32,
    /// Verified claims, used when refreshing the cookie.
    #[allow(dead_code)] // the seen middleware re-verifies the cookie itself
    pub(crate) token: SessionToken,
}

impl FromRequestParts<AppState> for Session {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = auth::cookie_token(&parts.headers).ok_or(ApiError::Unauthorized)?;
        load_session(state, token).await
    }
}

/// A session when the cookie is present and valid. Missing cookie leaves
/// [`Self::account_id`] empty. An invalid cookie is still unauthorized.
#[derive(Debug, Clone, Copy)]
pub struct MaybeSession {
    /// Account from the cookie, when one was sent and verified.
    pub account_id: Option<terra_core::domain::AccountId>,
}

impl FromRequestParts<AppState> for MaybeSession {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let Some(token) = auth::cookie_token(&parts.headers) else {
            return Ok(Self { account_id: None });
        };
        let session = load_session(state, token).await?;
        Ok(Self {
            account_id: Some(session.account_id),
        })
    }
}

async fn load_session(state: &AppState, token: &str) -> Result<Session, ApiError> {
    let claims = auth::verify(&state.settings.jwt_secret, token)?;
    let (ver, suspended) = session_flags(state, claims.account_id).await?;
    if suspended {
        return Err(ApiError::AccountSuspended);
    }
    if ver != claims.ver {
        return Err(ApiError::Unauthorized);
    }
    Ok(Session {
        account_id: terra_core::domain::AccountId::from_uuid(claims.account_id),
        ver: claims.ver,
        token: claims,
    })
}

pub(crate) async fn session_flags(
    state: &AppState,
    account: Uuid,
) -> Result<(i32, bool), ApiError> {
    if let Some(cached) = state.sessions.get(account) {
        return Ok(cached);
    }
    let id = terra_core::domain::AccountId::from_uuid(account);
    let row = state
        .db
        .with_conn(async |tx| accounts::session_row(tx, id).await)
        .await?;
    let suspended = row.status == "suspended";
    state.sessions.insert(account, row.session_ver, suspended);
    Ok((row.session_ver, suspended))
}

/// The idempotency key for this mutation, as the base of its ledger keys.
///
/// The client's header value is never used as a ledger key: it is bound to the
/// account ([`ledger_base_key`]), so another account, or the tick's own
/// deterministic keys, cannot collide with it. Handlers derive one key per
/// ledger leg from this with [`terra_db::ledger::derive_key`].
#[derive(Debug, Clone, Copy)]
pub struct IdempotencyKey(pub Uuid);

/// Namespace of every ledger key the API derives. The tick has its own.
const API_KEY_NS: Uuid = Uuid::from_u128(0x7465_7272_6173_7465_6164_0000_6170_6931);

/// `derive_key(API_NS, account ‖ client_key)`: the ledger base key of a request.
#[must_use]
pub fn ledger_base_key(account: terra_core::domain::AccountId, client_key: Uuid) -> Uuid {
    terra_db::ledger::derive_key(API_KEY_NS, &format!("{account}:{client_key}"))
}

impl FromRequestParts<AppState> for IdempotencyKey {
    type Rejection = ApiError;

    #[allow(clippy::unused_async_trait_impl)] // the trait method is async
    async fn from_request_parts(
        parts: &mut Parts,
        _state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        // The idempotency layer verifies the session and installs the derived
        // key. A route outside that layer has no business with a key.
        parts
            .extensions
            .get::<IdempotencyKey>()
            .copied()
            .ok_or_else(|| ApiError::validation("idempotency_key"))
    }
}

pub(crate) fn parse_key(headers: &axum::http::HeaderMap) -> Result<IdempotencyKey, ApiError> {
    let raw = headers
        .get("idempotency-key")
        .ok_or_else(|| ApiError::validation("idempotency_key"))?;
    let text = raw
        .to_str()
        .map_err(|_| ApiError::validation("idempotency_key"))?;
    let id = text
        .parse()
        .map_err(|_| ApiError::validation("idempotency_key"))?;
    Ok(IdempotencyKey(id))
}

/// JSON body. A parse failure is [`ApiError::Validation`] on `body`.
pub struct ValidJson<T>(pub T);

impl<S, T> FromRequest<S> for ValidJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match axum::Json::<T>::from_request(req, state).await {
            Ok(axum::Json(value)) => Ok(Self(value)),
            Err(err) => {
                tracing::debug!(error = %err, "rejected json body");
                Err(ApiError::validation("body"))
            }
        }
    }
}
