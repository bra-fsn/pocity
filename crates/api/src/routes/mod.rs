//! Route tables. Each module mounts paths relative to `/api/v1`.

mod config;
mod geo;
mod health;
mod me;
mod notifications;
mod world;

pub(crate) mod avatar;
pub(crate) mod business;
pub(crate) mod civic;
pub(crate) mod market;

use axum::Router;

use crate::state::AppState;

/// Every `/api/v1` route.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .merge(health::router())
        .merge(crate::auth::router())
        .merge(me::router())
        .merge(world::router())
        .merge(notifications::router())
        .merge(config::router())
        .merge(geo::router())
        .merge(market::router())
        .merge(business::router())
        .merge(avatar::router())
        .merge(civic::router())
}
