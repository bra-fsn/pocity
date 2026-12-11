//! Realtime gateway.
//!
//! Browsers connect with `WebSocket` (`GET /rt/ws`) or server-sent events
//! (`GET /rt/sse` plus `POST /rt/watch`). One process-wide core-NATS
//! subscription per subject fans messages out to those sockets. The process
//! keeps no game state.

mod auth;
mod conn;
mod error;
mod fanout;
mod frames;
mod hub;
mod metrics;
mod routes;
mod session;
mod state;

pub use session::{MemorySessions, Sessions};
pub use state::{DEV_JWT_SECRET, Limits, Settings, check_dev_secret};

use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

/// Serves the gateway until `cancel` fires, then asks every socket to close
/// and waits up to 10 seconds for them to finish.
///
/// # Errors
///
/// Returns an error when the JWT secret is shorter than 32 bytes or the HTTP
/// acceptor exits with an error.
pub async fn serve(
    listener: TcpListener,
    settings: Settings,
    cancel: CancellationToken,
) -> anyhow::Result<()> {
    state::run(listener, settings, cancel).await
}
