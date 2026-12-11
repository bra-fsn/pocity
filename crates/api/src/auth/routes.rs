//! `POST /auth/magic-link`, `GET /auth/callback`, `POST /auth/logout`.
//!
//! `/auth/*` does not use an idempotency key and stores nothing.

use crate::auth::{jwt, mail};
use crate::error::ApiError;
use crate::extract::Session;
use crate::extract::ValidJson;
use crate::state::AppState;
use crate::store::{DbError, Tx, accounts};
use axum::extract::{Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::Duration;
use rand::RngExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use terra_core::domain::AccountId;

/// Auth routes. Mounted at `/api/v1`.
pub(crate) fn router() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/auth/magic-link", axum::routing::post(magic_link))
        .route("/auth/callback", axum::routing::get(callback))
        .route("/auth/logout", axum::routing::post(logout))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MagicLinkBody {
    email: String,
    locale: String,
    /// Where the callback sends the browser afterwards. See [`valid_next`].
    #[serde(default)]
    next: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CallbackQuery {
    token: String,
    #[serde(default)]
    locale: Option<String>,
}

async fn magic_link(
    State(state): State<AppState>,
    ValidJson(body): ValidJson<MagicLinkBody>,
) -> Result<StatusCode, ApiError> {
    let email = normalize_email(&body.email)?;
    let locale = normalize_locale(&body.locale)?;
    let next = match body.next.as_deref() {
        Some(raw) if valid_next(raw) => Some(raw),
        Some(_) => return Err(ApiError::validation("next")),
        None => None,
    };
    let config = state.config.current();
    let limits = config.bundle().features.auth;
    // Login links live in real time: under TICK_ACCELERATION the game clock
    // would expire a 15-minute link in seconds.
    let now = chrono::Utc::now();
    let since = now - Duration::hours(1);
    let sent = state
        .db
        .with_conn(async |tx| accounts::count_login_tokens_since(tx, &email, since).await)
        .await?;
    let cap = i64::from(limits.magic_links_per_hour);
    if sent >= cap {
        return Err(ApiError::RateLimited { retry_after: 60 });
    }
    let mut raw = [0_u8; 32];
    rand::rng().fill(&mut raw);
    let hash = Sha256::digest(raw);
    let expires = now + Duration::minutes(i64::from(limits.token_minutes));
    let mut tx = state.db.tx().await?;
    accounts::create_login_token(&mut tx, &hash, &email, None, expires, next).await?;
    tx.commit().await?;
    let token_hex = hex_encode(&raw);
    let url = mail::link(&state.settings.public_url, &token_hex, &locale);
    mail::send_link(&state.mailer, &email, &locale, &url, limits.token_minutes).await?;
    tracing::info!("magic link sent");
    Ok(StatusCode::NO_CONTENT)
}

async fn callback(
    State(state): State<AppState>,
    Query(query): Query<CallbackQuery>,
) -> Result<Response, ApiError> {
    let raw = hex_decode(&query.token).ok_or(ApiError::Unauthorized)?;
    if raw.len() != 32 {
        return Err(ApiError::Unauthorized);
    }
    let hash = Sha256::digest(&raw);
    let wall = chrono::Utc::now();
    let now = state.now();
    let mut tx = state.db.tx().await?;
    let consumed = match accounts::consume_login_token(&mut tx, &hash, wall).await {
        Ok(consumed) => consumed,
        Err(DbError::NotFound) => return Err(ApiError::Unauthorized),
        Err(err) => return Err(err.into()),
    };
    let accounts::ConsumedToken {
        email,
        account_id: linked,
        next,
    } = consumed;
    let locale = query
        .locale
        .as_deref()
        .filter(|value| *value == "en" || *value == "hu")
        .unwrap_or("en");
    let account = match linked {
        Some(id) => accounts::account_by_email(&mut tx, &email)
            .await?
            .filter(|row| row.account_id == id)
            .ok_or(ApiError::Unauthorized)?,
        None => match accounts::account_by_email(&mut tx, &email).await? {
            Some(row) => row,
            None => create_account(&state, &mut tx, &email, locale).await?,
        },
    };
    accounts::set_token_account(&mut tx, &hash, account.account_id).await?;
    tx.commit().await?;
    let token = jwt::issue(
        &state.settings.jwt_secret,
        account.account_id.as_uuid(),
        account.session_ver,
        now,
    )?;
    let cookie = jwt::set_cookie(
        &token,
        state.settings.secure_cookie,
        state.settings.cookie_domain.as_deref(),
        false,
    );
    let cookie = HeaderValue::from_str(&cookie).map_err(ApiError::internal)?;
    // The stored value was validated on the way in; check again so a bad row
    // can never become an open redirect.
    let target = next
        .as_deref()
        .filter(|value| valid_next(value))
        .and_then(|value| HeaderValue::from_str(value).ok())
        .unwrap_or_else(|| HeaderValue::from_static("/"));
    Ok((
        StatusCode::FOUND,
        [(header::LOCATION, target), (header::SET_COOKIE, cookie)],
    )
        .into_response())
}

async fn logout(State(state): State<AppState>, session: Session) -> Result<Response, ApiError> {
    let mut tx = state.db.tx().await?;
    let ver = accounts::bump_session_ver(&mut tx, session.account_id).await?;
    tx.commit().await?;
    state.sessions.invalidate(session.account_id.as_uuid());
    tracing::info!(account = %session.account_id, session_ver = ver, "logged out");
    let cookie = jwt::set_cookie(
        "",
        state.settings.secure_cookie,
        state.settings.cookie_domain.as_deref(),
        true,
    );
    let cookie = HeaderValue::from_str(&cookie).map_err(ApiError::internal)?;
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response())
}

async fn create_account(
    state: &AppState,
    tx: &mut Tx<'_>,
    email: &str,
    locale: &str,
) -> Result<accounts::Account, ApiError> {
    let config = state.config.current();
    let name = random_display_name(&config.bundle().names, locale)?;
    let id = AccountId::from_uuid(terra_core::ids::new_v7());
    Ok(accounts::create_account(tx, id, email, &name, locale).await?)
}

pub(crate) fn random_display_name(
    names: &terra_core::config::NamesConfig,
    locale: &str,
) -> Result<String, ApiError> {
    let words = names
        .words
        .get(locale)
        .or_else(|| names.words.get("en"))
        .ok_or_else(|| ApiError::internal("names have no locale"))?;
    let mut rng = rand::rng();
    let mut parts = Vec::new();
    for class in &names.display.pattern {
        let class_words = words
            .get(class)
            .ok_or_else(|| ApiError::internal("name class missing"))?;
        if class_words.is_empty() {
            return Err(ApiError::internal("name class empty"));
        }
        let index = rng.random_range(0..class_words.len());
        let (_id, label) = class_words
            .iter()
            .nth(index)
            .ok_or_else(|| ApiError::internal("name pick"))?;
        parts.push(label.clone());
    }
    Ok(parts.join(" "))
}

/// Renders `name_parts` with the locale's word list.
///
/// # Errors
///
/// Returns [`ApiError::Validation`] when a part is not in the list.
pub(crate) fn render_name_parts(
    names: &terra_core::config::NamesConfig,
    locale: &str,
    parts: &std::collections::BTreeMap<String, String>,
) -> Result<String, ApiError> {
    let words = names
        .words
        .get(locale)
        .or_else(|| names.words.get("en"))
        .ok_or_else(|| ApiError::validation("name_parts"))?;
    if parts.len() != names.display.pattern.len() {
        return Err(ApiError::validation("name_parts"));
    }
    let mut rendered = Vec::new();
    for class in &names.display.pattern {
        let Some(id) = parts.get(class) else {
            return Err(ApiError::validation("name_parts"));
        };
        let Some(label) = words.get(class).and_then(|map| map.get(id)) else {
            return Err(ApiError::validation("name_parts"));
        };
        rendered.push(label.clone());
    }
    Ok(rendered.join(" "))
}

/// `true` for a post-sign-in target we may redirect to: `/`, `/business/`,
/// or a path that starts with `/?` or `/business/?`. Always a relative path on
/// this origin; no scheme, host, backslash or control character.
pub(crate) fn valid_next(next: &str) -> bool {
    if next.len() > 256
        || next
            .chars()
            .any(|c| c.is_control() || c == '\\' || c == ' ')
    {
        return false;
    }
    next == "/" || next == "/business/" || next.starts_with("/?") || next.starts_with("/business/?")
}

fn normalize_email(email: &str) -> Result<String, ApiError> {
    let email = email.trim().to_ascii_lowercase();
    if email.len() > 254 || email.chars().any(char::is_whitespace) {
        return Err(ApiError::validation("email"));
    }
    let Some((local, domain)) = email.rsplit_once('@') else {
        return Err(ApiError::validation("email"));
    };
    if local.is_empty() || !domain.contains('.') || domain.starts_with('.') || domain.ends_with('.')
    {
        return Err(ApiError::validation("email"));
    }
    Ok(email)
}

fn normalize_locale(locale: &str) -> Result<String, ApiError> {
    match locale {
        "en" | "hu" => Ok(locale.to_owned()),
        _ => Err(ApiError::validation("locale")),
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let hi = hex_nibble(bytes[index])?;
        let lo = hex_nibble(bytes[index + 1])?;
        out.push((hi << 4) | lo);
        index += 2;
    }
    Some(out)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::valid_next;

    #[test]
    fn accepts_only_the_allowlist() {
        for ok in [
            "/",
            "/business/",
            "/?plot=abc",
            "/?city=1#x",
            "/business/?lang=hu",
        ] {
            assert!(valid_next(ok), "{ok}");
        }
    }

    #[test]
    fn rejects_open_redirects_and_other_paths() {
        for bad in [
            "",
            "https://evil.example/",
            "//evil.example/",
            "/\\evil.example",
            "/\\/evil.example",
            "///evil.example",
            "http:/evil.example",
            "javascript:alert(1)",
            "/business",
            "/businessx/",
            "/admin/",
            "/api/v1/me",
            "business/",
            "/?a=b\r\nSet-Cookie: x=1",
            "/?a b",
            "/\t",
            "/%2f%2fevil.example",
        ] {
            assert!(!valid_next(bad), "{bad:?}");
        }
        assert!(!valid_next(&format!("/?{}", "a".repeat(300))));
    }
}
