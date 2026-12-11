//! Terrastead HTTP API.
//!
//! [`app`] builds the router used by the binary and the tests. Route modules
//! for the market, businesses, avatars, and civic actions are stubs until
//! those tasks land.

#![forbid(unsafe_code)]

pub mod auth;
pub mod avatar;
pub mod business;
pub mod civic;
pub mod error;
pub mod events;
pub mod extract;
pub mod geo;
pub mod market;
pub mod middleware;
pub mod onboarding;
pub mod pricing;
pub mod routes;
pub mod state;
pub mod store;
pub mod views;

pub use error::ApiError;
pub use state::AppState;
pub use store::{Db, Tx};

#[cfg(test)]
pub(crate) mod tests;

use axum::Router;
use tower::ServiceBuilder;

use crate::middleware::{csrf, idempotency, metrics, ratelimit, seen};

/// The `/api/v1` router, with the shared middleware.
pub fn app(state: AppState) -> Router {
    let api = routes::router()
        .fallback(async || ApiError::NotFound)
        .layer(
            ServiceBuilder::new()
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    metrics::layer,
                ))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    ratelimit::layer,
                ))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    csrf::layer,
                ))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    idempotency::layer,
                ))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    seen::layer,
                )),
        )
        .with_state(state);
    Router::new().nest("/api/v1", api)
}

/// Refreshes `terra_players_active` every minute until shutdown.
pub fn spawn_player_gauge(state: AppState) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            tokio::select! {
                () = state.cancel.cancelled() => break,
                _ = ticker.tick() => refresh_players(&state).await,
            }
        }
    });
}

async fn refresh_players(state: &AppState) {
    let since = state.now() - chrono::Duration::hours(24);
    match state
        .db
        .with_conn(async |tx| store::accounts::players_seen_since(tx, since).await)
        .await
    {
        Ok(count) => {
            let active = u64::try_from(count).unwrap_or(0);
            #[allow(clippy::cast_precision_loss)]
            ::metrics::gauge!("terra_players_active").set(active as f64);
        }
        Err(err) => {
            tracing::warn!(error = %err, "player gauge failed");
        }
    }
}
