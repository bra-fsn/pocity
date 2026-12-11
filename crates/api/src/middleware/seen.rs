//! Updates `last_seen_at` after the handler, at most once every five minutes.
//!
//! The away summary for the request is computed inside the handler, so this
//! runs afterwards. A cookie that is close to expiry is refreshed here.

use axum::extract::{Request, State};
use axum::http::header;
use axum::middleware::Next;
use axum::response::Response;

use crate::auth::{self, issue, set_cookie, should_refresh};
use crate::state::AppState;
use crate::store::accounts;

pub(crate) async fn layer(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let refresh = refresh_token(&state, &request);
    let account = peek_account(&state, &request);
    let mut response = next.run(request).await;
    if let Some(account) = account
        && !state.touches.recently(account)
    {
        let id = terra_core::domain::AccountId::from_uuid(account);
        let now = state.now();
        let touched = state
            .db
            .with_conn(async |tx| accounts::touch_last_seen(tx, id, now).await)
            .await;
        if let Err(err) = touched {
            tracing::warn!(error = %err, "last seen");
        } else {
            state.touches.mark(account);
        }
    }
    if let Some(token) = refresh
        && !response.headers().contains_key(header::SET_COOKIE)
        && let Ok(value) = axum::http::HeaderValue::from_str(&token)
    {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

fn peek_account(state: &AppState, request: &Request) -> Option<uuid::Uuid> {
    let token = auth::cookie_token(request.headers())?;
    let claims = auth::verify(&state.settings.jwt_secret, token).ok()?;
    Some(claims.account_id)
}

fn refresh_token(state: &AppState, request: &Request) -> Option<String> {
    let raw = auth::cookie_token(request.headers())?;
    let claims = auth::verify(&state.settings.jwt_secret, raw).ok()?;
    if !should_refresh(claims, state.now()) {
        return None;
    }
    let token = issue(
        &state.settings.jwt_secret,
        claims.account_id,
        claims.ver,
        state.now(),
    )
    .ok()?;
    Some(set_cookie(
        &token,
        state.settings.secure_cookie,
        state.settings.cookie_domain.as_deref(),
        false,
    ))
}
