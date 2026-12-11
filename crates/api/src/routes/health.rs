//! `GET /health`.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde_json::json;

use crate::state::AppState;
use crate::store;

pub(crate) fn router() -> axum::Router<AppState> {
    axum::Router::new().route("/health", axum::routing::get(health))
}

async fn health(State(state): State<AppState>) -> impl IntoResponse {
    let db = if store::ping(&state.db).await.is_ok() {
        "ok"
    } else {
        "down"
    };
    let nats = match &state.nats {
        Some(client) => match client.connection_state() {
            async_nats::connection::State::Connected => "ok",
            _ => "down",
        },
        None => "down",
    };
    let status = if db == "ok" { "ok" } else { "down" };
    let code = if db == "ok" {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let body = json!({
        "status": status,
        "db": db,
        "nats": nats,
        "config_version": state.config.version(),
        "clock": {
            "acceleration": state.clock.acceleration(),
            "epoch": state.clock.epoch(),
        },
    });
    (code, axum::Json(body))
}
