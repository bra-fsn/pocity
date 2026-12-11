//! `terra_session` cookie, HS256 JWT, and the client address.
//!
//! Claims are `sub` (account id), `ver` (session version), and `exp`. A
//! missing cookie is an anonymous spectator. A present cookie that does not
//! verify is rejected, so a stale token is not silently downgraded.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::extract::ConnectInfo;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderMap, header};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
use serde::Deserialize;
use terra_core::domain::AccountId;
use terra_core::net::{self, TrustedProxies};
use uuid::Uuid;

use crate::session::SessionCache;
use crate::state::AppState;

const COOKIE_NAME: &str = "terra_session";
pub(crate) const CSRF_HEADER: &str = "x-terra-csrf";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Identity {
    pub account: Option<AccountId>,
    pub ver: Option<i32>,
}

impl Identity {
    pub(crate) const fn anonymous() -> Self {
        Self {
            account: None,
            ver: None,
        }
    }

    pub(crate) const fn account(account: AccountId, ver: i32) -> Self {
        Self {
            account: Some(account),
            ver: Some(ver),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum AuthReject {
    Unauthorized,
    Unavailable,
}

#[derive(Debug, Deserialize)]
struct Claims {
    sub: String,
    ver: i64,
    exp: i64,
}

/// Resolves the caller from the `terra_session` cookie.
///
/// # Errors
///
/// [`AuthReject::Unauthorized`] when the cookie is present but the token or
/// the session version does not check out. [`AuthReject::Unavailable`] when
/// the database cannot answer.
pub(crate) async fn authenticate(
    secret: &[u8],
    headers: &HeaderMap,
    sessions: &SessionCache,
) -> Result<Identity, AuthReject> {
    let token = match session_cookie(headers) {
        Cookie::Absent => return Ok(Identity::anonymous()),
        Cookie::Value(token) => token,
    };
    let claims = decode_claims(secret, token).ok_or(AuthReject::Unauthorized)?;
    let account = parse_account(&claims.sub).ok_or(AuthReject::Unauthorized)?;
    let ver = i32::try_from(claims.ver).map_err(|_| AuthReject::Unauthorized)?;
    match sessions.matches(account, ver).await {
        Ok(true) => Ok(Identity::account(account, ver)),
        Ok(false) => Err(AuthReject::Unauthorized),
        Err(err) => {
            tracing::warn!(error = %err, "session version lookup failed");
            Err(AuthReject::Unavailable)
        }
    }
}

pub(crate) fn csrf_ok(headers: &HeaderMap) -> bool {
    headers
        .get(CSRF_HEADER)
        .and_then(|value| value.to_str().ok())
        == Some("1")
}

/// The client address: the socket peer unless it is a trusted proxy, in which
/// case the rightmost untrusted `X-Forwarded-For` hop (or `X-Real-IP`).
pub(crate) fn client_ip(
    trusted: &TrustedProxies,
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
) -> IpAddr {
    let Some(peer) = peer.map(|sock| sock.ip()) else {
        return IpAddr::V4(Ipv4Addr::UNSPECIFIED);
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
    net::client_ip(peer, trusted, forwarded.as_deref(), real)
}

pub(crate) struct ClientIp(pub IpAddr);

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
            .map(|info| info.0);
        Ok(Self(client_ip(
            &state.trusted_proxies,
            &parts.headers,
            peer,
        )))
    }
}

enum Cookie<'a> {
    Absent,
    Value(&'a str),
}

fn session_cookie(headers: &HeaderMap) -> Cookie<'_> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(text) = value.to_str() else {
            continue;
        };
        for part in text.split(';') {
            let part = part.trim();
            let Some((name, raw)) = part.split_once('=') else {
                continue;
            };
            if name.trim() != COOKIE_NAME {
                continue;
            }
            return Cookie::Value(raw.trim().trim_matches('"'));
        }
    }
    Cookie::Absent
}

fn decode_claims(secret: &[u8], token: &str) -> Option<Claims> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;
    validation.validate_nbf = false;
    validation.leeway = 60;
    validation.set_required_spec_claims(&["exp"]);
    let key = DecodingKey::from_secret(secret).ok()?;
    let data = decode::<Claims>(token, &key, &validation).ok()?;
    if data.claims.exp <= 0 {
        return None;
    }
    Some(data.claims)
}

fn parse_account(sub: &str) -> Option<AccountId> {
    let id = Uuid::parse_str(sub).ok()?;
    Some(AccountId::from_uuid(id))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::net::Ipv4Addr;
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use axum::http::HeaderValue;
    use jsonwebtoken::{EncodingKey, Header};
    use terra_core::domain::AccountId;
    use terra_core::ids::new_v7;

    use super::*;
    use crate::session::{MemorySessions, Sessions};

    const SECRET: &str = "dev-only-not-for-production-jwt-secret";

    fn token(account: AccountId, ver: i64, exp: i64) -> String {
        let claims = serde_json::json!({
            "sub": account.as_uuid(),
            "ver": ver,
            "exp": exp,
        });
        jsonwebtoken::encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(SECRET.as_bytes()).expect("key"),
        )
        .expect("sign")
    }

    fn future_exp() -> i64 {
        i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_secs()
                + 3600,
        )
        .expect("exp")
    }

    fn headers_with_cookie(cookie: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_str(cookie).expect("cookie"),
        );
        headers
    }

    fn cache_with(account: AccountId, ver: i32) -> SessionCache {
        let memory = Arc::new(MemorySessions::new());
        memory.insert(account, ver);
        SessionCache::new(Sessions::Memory(memory), std::time::Duration::from_secs(60))
    }

    #[test]
    fn forwarded_for_is_believed_only_from_a_trusted_peer() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("1.2.3.4, 198.51.100.20"),
        );
        let peer = Some(SocketAddr::from((Ipv4Addr::new(172, 18, 0, 2), 1)));
        let trusted = TrustedProxies::parse("172.18.0.0/16").unwrap();
        assert_eq!(
            client_ip(&trusted, &headers, peer),
            IpAddr::V4(Ipv4Addr::new(198, 51, 100, 20))
        );
        assert_eq!(
            client_ip(&TrustedProxies::none(), &headers, peer),
            IpAddr::V4(Ipv4Addr::new(172, 18, 0, 2))
        );
    }

    #[tokio::test]
    async fn missing_cookie_is_anonymous_and_bad_cookie_is_rejected() {
        let account = AccountId::from_uuid(new_v7());
        let sessions = cache_with(account, 1);
        let anon = authenticate(SECRET.as_bytes(), &HeaderMap::new(), &sessions)
            .await
            .expect("anon");
        assert_eq!(anon, Identity::anonymous());

        let headers = headers_with_cookie("terra_session=not-a-jwt");
        let err = authenticate(SECRET.as_bytes(), &headers, &sessions)
            .await
            .expect_err("bad");
        assert!(matches!(err, AuthReject::Unauthorized));
    }

    #[tokio::test]
    async fn ver_must_match_the_cached_row() {
        let account = AccountId::from_uuid(new_v7());
        let sessions = cache_with(account, 7);
        let ok = token(account, 7, future_exp());
        let headers = headers_with_cookie(&format!("other=1; terra_session={ok}"));
        let identity = authenticate(SECRET.as_bytes(), &headers, &sessions)
            .await
            .expect("ok");
        assert_eq!(identity, Identity::account(account, 7));

        let stale = token(account, 6, future_exp());
        let headers = headers_with_cookie(&format!("terra_session={stale}"));
        let err = authenticate(SECRET.as_bytes(), &headers, &sessions)
            .await
            .expect_err("stale");
        assert!(matches!(err, AuthReject::Unauthorized));
    }

    #[test]
    fn csrf_header_must_be_the_digit_one() {
        let mut headers = HeaderMap::new();
        assert!(!csrf_ok(&headers));
        headers.insert(CSRF_HEADER, HeaderValue::from_static("1"));
        assert!(csrf_ok(&headers));
        headers.insert(CSRF_HEADER, HeaderValue::from_static("true"));
        assert!(!csrf_ok(&headers));
    }
}
