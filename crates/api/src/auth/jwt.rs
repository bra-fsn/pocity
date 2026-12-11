//! Session cookie and HS256 tokens.
//!
//! Claims are `sub` (account id) and `ver` (session version). Logout bumps
//! `ver`, which rejects every token still carrying the old one.

use std::time::Duration;

use axum::http::header::{self, HeaderMap};
use chrono::{DateTime, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::ApiError;

const COOKIE: &str = "terra_session";
const THIRTY_DAYS: Duration = Duration::from_hours(720);
const SEVEN_DAYS: Duration = Duration::from_hours(168);

#[derive(Debug, Serialize, Deserialize)]
struct Claims {
    sub: String,
    ver: i32,
    exp: u64,
    iat: u64,
}

/// A verified session token.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SessionToken {
    /// Account.
    pub account_id: Uuid,
    /// `accounts.session_ver` at issue time.
    pub ver: i32,
    /// Unix expiry.
    pub exp: u64,
}

/// Signs a 30-day token.
///
/// # Errors
///
/// Returns [`ApiError::Internal`] when signing fails.
pub(crate) fn issue(
    secret: &[u8],
    account_id: Uuid,
    ver: i32,
    now: DateTime<Utc>,
) -> Result<String, ApiError> {
    let iat = unix(now);
    let exp = iat.saturating_add(THIRTY_DAYS.as_secs());
    let claims = Claims {
        sub: account_id.to_string(),
        ver,
        exp,
        iat,
    };
    encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(secret).map_err(ApiError::internal)?,
    )
    .map_err(ApiError::internal)
}

/// Verifies a token. An expired or mistyped token is an error.
///
/// # Errors
///
/// Returns [`ApiError::Unauthorized`] when the token is not acceptable.
pub(crate) fn verify(secret: &[u8], token: &str) -> Result<SessionToken, ApiError> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;
    let data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret).map_err(ApiError::internal)?,
        &validation,
    )
    .map_err(|_| ApiError::Unauthorized)?;
    let account_id = data
        .claims
        .sub
        .parse()
        .map_err(|_| ApiError::Unauthorized)?;
    Ok(SessionToken {
        account_id,
        ver: data.claims.ver,
        exp: data.claims.exp,
    })
}

/// True when the token should be reissued.
#[must_use]
pub(crate) fn should_refresh(token: SessionToken, now: DateTime<Utc>) -> bool {
    let exp = DateTime::from_timestamp(i64::try_from(token.exp).unwrap_or(0), 0);
    exp.is_some_and(|exp| {
        exp.signed_duration_since(now) < chrono::Duration::from_std(SEVEN_DAYS).unwrap_or_default()
    })
}

/// Reads `terra_session` from the Cookie header.
#[must_use]
pub(crate) fn cookie_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in value.split(';') {
        let part = part.trim();
        if let Some(token) = part.strip_prefix("terra_session=")
            && !token.is_empty()
        {
            return Some(token);
        }
    }
    None
}

/// `Set-Cookie` value. `clear` logs the browser out.
#[must_use]
pub(crate) fn set_cookie(token: &str, secure: bool, domain: Option<&str>, clear: bool) -> String {
    let max_age = if clear { 0 } else { THIRTY_DAYS.as_secs() };
    let value = if clear { "" } else { token };
    let secure = if secure { "; Secure" } else { "" };
    let domain = domain
        .filter(|name| is_cookie_domain(name))
        .map_or_else(String::new, |name| format!("; Domain={name}"));
    format!("{COOKIE}={value}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}{domain}{secure}")
}

/// A host name safe to put in a `Domain` attribute: letters, digits, dots and
/// hyphens, with an optional leading dot.
fn is_cookie_domain(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

fn unix(now: DateTime<Utc>) -> u64 {
    u64::try_from(now.timestamp()).unwrap_or(0)
}
