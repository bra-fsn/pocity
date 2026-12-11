//! HTTP Basic checks, the success cache, and the lockout shared with NATS.

use std::net::IpAddr;
use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::auth::{self, CacheEntry, Strike};
use crate::state::AppState;

const REALM: &str = "Basic realm=\"terrastead-admin\"";

/// Argon2 verifications allowed at once. Each takes 64 MiB on the blocking
/// pool, so a burst of bad logins must not queue behind it; the rest get 429.
const VERIFY_SLOTS: usize = 4;
static VERIFY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(VERIFY_SLOTS);

/// A rejected login or a disallowed address.
pub struct AuthFailure {
    status: StatusCode,
    challenge: bool,
    retry_after_ms: Option<u64>,
}

impl IntoResponse for AuthFailure {
    fn into_response(self) -> Response {
        let code = match self.status {
            StatusCode::FORBIDDEN => "forbidden",
            StatusCode::TOO_MANY_REQUESTS => "rate_limited",
            _ => "unauthorized",
        };
        let body = serde_json::json!({"error": {"code": code, "key": format!("err.{code}"), "params": {}}});
        let mut response = (self.status, axum::Json(body)).into_response();
        if self.challenge
            && let Ok(value) = HeaderValue::from_str(REALM)
        {
            response.headers_mut().insert("www-authenticate", value);
        }
        if let Some(ms) = self.retry_after_ms {
            let seconds = ms.div_ceil(1_000).max(1);
            if let Ok(value) = HeaderValue::from_str(&seconds.to_string()) {
                response.headers_mut().insert("retry-after", value);
            }
        }
        response
    }
}

/// The operator name, also returned to nginx as `X-Admin-User`.
pub struct Operator {
    /// `ADMIN_USERS` name.
    pub name: String,
}

/// Socket or forwarded address.
pub struct ClientIp(pub IpAddr);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = std::convert::Infallible;

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "the trait requires an async fn"
    )]
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|info| info.0.ip());
        Ok(Self(client_ip(
            &state.auth.trusted_proxies,
            &parts.headers,
            peer,
        )))
    }
}

impl FromRequestParts<AppState> for Operator {
    type Rejection = AuthFailure;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|info| info.0.ip());
        authenticate(state, &parts.headers, peer).await
    }
}

impl Operator {
    /// Adds `X-Admin-User` to a successful auth-request response.
    pub fn header_response(&self) -> Response {
        let mut response = Response::new(Body::empty());
        if let Ok(value) = HeaderValue::from_str(&self.name) {
            response.headers_mut().insert("x-admin-user", value);
        }
        response
    }
}

/// Verifies the request. A lock is checked before the five-minute cache.
///
/// # Errors
///
/// [`AuthFailure`] on a bad password, a lock, or an address outside the allowlist.
pub async fn authenticate(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<IpAddr>,
) -> Result<Operator, AuthFailure> {
    let ip = client_ip(&state.auth.trusted_proxies, headers, peer);
    if !state.auth.allow.permits(ip) {
        return Err(AuthFailure {
            status: StatusCode::FORBIDDEN,
            challenge: false,
            retry_after_ms: None,
        });
    }
    let header = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .ok_or(unauthorized(None))?;
    let (user, password) = auth::parse_basic(header).map_err(|_| unauthorized(None))?;
    let ip_key = ip.to_string();
    pull_remote(state, &ip_key).await;
    let now = auth::now_ms();
    let digest = auth::header_digest(header);
    let locked = state
        .auth
        .lockouts
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .blocked(&ip_key, &user, now);
    if let Some(left) = locked {
        return Err(unauthorized(Some(left)));
    }
    if cache_allows(state, &user, digest, now) {
        return Ok(Operator { name: user });
    }
    // Bound the expensive part first; a refused request costs no strike.
    let Ok(permit) = VERIFY.try_acquire() else {
        return Err(AuthFailure {
            status: StatusCode::TOO_MANY_REQUESTS,
            challenge: false,
            retry_after_ms: Some(1_000),
        });
    };
    // Count this attempt as failed before verifying: the lock check and the
    // increment are one step, so parallel guesses cannot all slip under it.
    let reserved = {
        let mut guard = state
            .auth
            .lockouts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .reserve(&ip_key, &user, auth::now_ms())
            .map(|()| guard.ip_strike(&ip_key))
    };
    let strike = match reserved {
        Ok(strike) => strike,
        Err(left) => return Err(unauthorized(Some(left))),
    };
    if let Some(strike) = strike {
        push_remote(state, &ip_key, &strike).await;
    }
    let phc = state
        .auth
        .users
        .iter()
        .find(|item| item.name == user)
        .map(|item| item.phc.clone());
    let dummy = state.auth.dummy_phc.clone();
    let password_ok = tokio::task::spawn_blocking(move || {
        if let Some(stored) = phc {
            auth::verify_password(&stored, &password).is_ok()
        } else {
            let _ = auth::verify_password(&dummy, &password);
            false
        }
    })
    .await
    .unwrap_or(false);
    drop(permit);
    if !password_ok {
        let left = state
            .auth
            .lockouts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .blocked(&ip_key, &user, auth::now_ms());
        return Err(unauthorized(left));
    }
    note_success(state, &ip_key, &user, digest).await;
    Ok(Operator { name: user })
}

/// The client address; see [`terra_core::net::client_ip`]. The socket peer is
/// used unless it is in `ADMIN_TRUSTED_PROXIES`.
pub fn client_ip(
    trusted: &auth::TrustedProxies,
    headers: &HeaderMap,
    peer: Option<IpAddr>,
) -> IpAddr {
    let Some(peer_ip) = peer else {
        return IpAddr::from([0, 0, 0, 0]);
    };
    let forwarded: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect();
    let forwarded = (!forwarded.is_empty()).then(|| forwarded.join(","));
    let real = headers
        .get("x-real-ip")
        .and_then(|value| value.to_str().ok());
    terra_core::net::client_ip(peer_ip, trusted, forwarded.as_deref(), real)
}

fn unauthorized(retry_after_ms: Option<u64>) -> AuthFailure {
    AuthFailure {
        status: StatusCode::UNAUTHORIZED,
        challenge: true,
        retry_after_ms,
    }
}

fn cache_allows(state: &AppState, user: &str, digest: [u8; 32], now: u64) -> bool {
    let mut cache = state
        .auth
        .cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    cache.retain(|entry| entry.until_ms > now);
    auth::cache_hit(&cache, user, digest, now)
}

async fn note_success(state: &AppState, ip: &str, user: &str, digest: [u8; 32]) {
    {
        let mut guard = state
            .auth
            .lockouts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.succeed(ip, user);
        let mut cache = state
            .auth
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = auth::now_ms();
        cache.retain(|entry| {
            entry.until_ms > now && !(entry.user == user && entry.digest == digest)
        });
        cache.push(CacheEntry {
            user: user.to_owned(),
            digest,
            until_ms: now.saturating_add(auth::CACHE_MS),
        });
    }
    delete_remote(state, ip).await;
}

#[derive(Debug, Serialize, Deserialize)]
struct FailDoc {
    failures: u32,
    locked_until_ms: Option<u64>,
}

async fn pull_remote(state: &AppState, ip: &str) {
    let Some(client) = &state.nats else {
        return;
    };
    let Ok(store) = crate::ops::kv_bucket(client, "locks").await else {
        return;
    };
    let Ok(Some(entry)) = store.entry(auth::fail_key(ip)).await else {
        return;
    };
    let Ok(doc) = serde_json::from_slice::<FailDoc>(&entry.value) else {
        return;
    };
    let strike = Strike {
        failures: doc.failures,
        locked_until_ms: doc.locked_until_ms,
        last_ms: auth::now_ms(),
    };
    state
        .auth
        .lockouts
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .merge_ip(ip, &strike);
}

async fn push_remote(state: &AppState, ip: &str, strike: &Strike) {
    let Some(client) = &state.nats else {
        return;
    };
    let Ok(store) = crate::ops::kv_bucket(client, "locks").await else {
        return;
    };
    let doc = FailDoc {
        failures: strike.failures,
        locked_until_ms: strike.locked_until_ms,
    };
    let Ok(bytes) = serde_json::to_vec(&doc) else {
        return;
    };
    if store.put(auth::fail_key(ip), bytes.into()).await.is_err() {
        tracing::warn!("admin lockout could not be written to nats");
    }
}

async fn delete_remote(state: &AppState, ip: &str) {
    let Some(client) = &state.nats else {
        return;
    };
    let Ok(store) = crate::ops::kv_bucket(client, "locks").await else {
        return;
    };
    let _ = store.delete(auth::fail_key(ip)).await;
}
