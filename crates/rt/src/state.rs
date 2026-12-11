//! Process settings and the accept loop.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use terra_core::net::TrustedProxies;

use crate::fanout;
use crate::hub::Hub;
use crate::routes;
use crate::session::{SESSION_CACHE_TTL, SessionCache, Sessions};

const DRAIN: Duration = Duration::from_secs(10);
const JWT_MIN_BYTES: usize = 32;

/// The JWT secret shipped in `.env.example`. Anyone can read it.
pub const DEV_JWT_SECRET: &str = "dev-only-not-for-production-jwt-secret";

/// Refuses the shipped dev secret unless `dev` (`TERRA_DEV=1`) is set.
///
/// # Errors
///
/// Returns an error when the secret is the dev one and `dev` is false.
pub fn check_dev_secret(secret: &str, dev: bool) -> anyhow::Result<()> {
    if secret == DEV_JWT_SECRET && !dev {
        anyhow::bail!("JWT_SECRET is the shipped dev secret; set a real one or TERRA_DEV=1");
    }
    Ok(())
}

/// Per-IP and per-account connection caps.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Sockets allowed from one client address.
    pub per_ip: u32,
    /// Sockets allowed for one account, across addresses.
    pub per_account: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            per_ip: 10,
            per_account: 5,
        }
    }
}

/// What [`crate::serve`] needs besides the listener.
pub struct Settings {
    /// JWT `ver` lookups.
    pub sessions: Sessions,
    /// Core NATS. `None` serves sockets without fan-out, for tests.
    pub nats: Option<async_nats::Client>,
    /// HS256 secret. Fewer than 32 bytes is refused.
    pub jwt_secret: String,
    /// Connection caps. The spec defaults are [`Limits::default`].
    pub limits: Limits,
    /// Prometheus `/metrics` bind address. `None` leaves metrics to the
    /// process-global recorder, if one is already installed.
    pub metrics: Option<SocketAddr>,
    /// Peers whose `X-Forwarded-For` / `X-Real-IP` are believed
    /// (`RT_TRUSTED_PROXIES`). [`TrustedProxies::none`] trusts no header.
    pub trusted_proxies: TrustedProxies,
}

#[derive(Clone)]
pub(crate) struct AppState {
    pub hub: Arc<Hub>,
    pub sessions: Arc<SessionCache>,
    pub sessions_source: Sessions,
    pub jwt_secret: Arc<[u8]>,
    pub config_version: Arc<AtomicU64>,
    pub nats: Option<async_nats::Client>,
    pub cancel: CancellationToken,
    pub trusted_proxies: Arc<TrustedProxies>,
}

pub(crate) async fn run(
    listener: TcpListener,
    settings: Settings,
    cancel: CancellationToken,
) -> anyhow::Result<()> {
    if settings.jwt_secret.len() < JWT_MIN_BYTES {
        anyhow::bail!("jwt secret must be at least 32 bytes");
    }
    if let Some(addr) = settings.metrics {
        crate::metrics::install(addr)?;
    }
    let local = listener.local_addr().context_addr()?;
    let config_version = Arc::new(AtomicU64::new(0));
    let hub = Arc::new(Hub::new(settings.limits));
    let sessions = Arc::new(SessionCache::new(
        settings.sessions.clone(),
        SESSION_CACHE_TTL,
    ));
    let state = AppState {
        hub: Arc::clone(&hub),
        sessions,
        sessions_source: settings.sessions,
        jwt_secret: Arc::from(settings.jwt_secret.into_bytes()),
        config_version: Arc::clone(&config_version),
        nats: settings.nats.clone(),
        cancel: cancel.clone(),
        trusted_proxies: Arc::new(settings.trusted_proxies),
    };

    if let Some(client) = settings.nats {
        let hub_for_fanout = Arc::clone(&hub);
        let cancel_fanout = cancel.clone();
        let config_client = client.clone();
        tokio::spawn(async move {
            fanout::run(client, hub_for_fanout, cancel_fanout).await;
        });
        let version = Arc::clone(&config_version);
        let cancel_config = cancel.clone();
        tokio::spawn(async move {
            Box::pin(fanout::watch_config(config_client, version, cancel_config)).await;
        });
    }

    let app = routes::router(state);
    tracing::info!(%local, "gateway listening");
    let drain_hub = Arc::clone(&hub);
    let drain_cancel = cancel.clone();
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        drain_cancel.cancelled().await;
        tracing::info!("draining connections");
        drain_hub.shutdown().await;
        let _ = tokio::time::timeout(DRAIN, drain_hub.until_idle()).await;
    })
    .await
    .map_err(|err| anyhow::anyhow!("http server: {err}"))?;
    cancel.cancel();
    Ok(())
}

trait LocalAddrErr<T> {
    fn context_addr(self) -> anyhow::Result<T>;
}

impl<T> LocalAddrErr<T> for std::io::Result<T> {
    fn context_addr(self) -> anyhow::Result<T> {
        self.map_err(|err| anyhow::anyhow!("local address: {err}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dev_secret_is_refused_without_terra_dev() {
        assert!(check_dev_secret(DEV_JWT_SECRET, false).is_err());
        assert!(check_dev_secret(DEV_JWT_SECRET, true).is_ok());
        assert!(check_dev_secret("some-other-secret-of-32-bytes-plus!", false).is_ok());
    }
}
