//! Per-account and per-IP token buckets.
//!
//! Limits are read from `features.rate_limits` on every request.

use axum::extract::{ConnectInfo, Request, State};
use axum::middleware::Next;
use axum::response::Response;
use std::net::SocketAddr;

use crate::auth;
use crate::error::ApiError;
use crate::middleware::csrf::is_mutation;
use crate::state::AppState;

pub(crate) async fn layer(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let limits = state.config.current().bundle().features.rate_limits.clone();
    let mutating = is_mutation(request.method());
    let who = client_key(&state, &request);
    let (burst, rate, prefix) = if mutating {
        (
            f64::from(limits.mutate_burst),
            f64::from(limits.mutate_per_s),
            "m",
        )
    } else {
        (
            f64::from(limits.read_per_s),
            f64::from(limits.read_per_s),
            "r",
        )
    };
    let key = format!("{prefix}:{who}");
    if let Err(retry_after) = state.limits.take(&key, burst, rate) {
        return Err(ApiError::RateLimited { retry_after });
    }
    Ok(next.run(request).await)
}

fn client_key(state: &AppState, request: &Request) -> String {
    if let Some(token) = auth::cookie_token(request.headers())
        && let Ok(session) = auth::verify(&state.settings.jwt_secret, token)
    {
        return session.account_id.to_string();
    }
    if let Some(ip) = header_ip(request, "x-real-ip") {
        return ip;
    }
    if let Some(ip) = forwarded(request) {
        return ip;
    }
    if let Some(ConnectInfo(addr)) = request.extensions().get::<ConnectInfo<SocketAddr>>() {
        return addr.ip().to_string();
    }
    String::from("anonymous")
}

fn header_ip(request: &Request, name: &str) -> Option<String> {
    let value = request.headers().get(name)?.to_str().ok()?.trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_owned())
    }
}

fn forwarded(request: &Request) -> Option<String> {
    let value = request.headers().get("x-forwarded-for")?.to_str().ok()?;
    let first = value.split(',').next()?.trim();
    if first.is_empty() {
        None
    } else {
        Some(first.to_owned())
    }
}
