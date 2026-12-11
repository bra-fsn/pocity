//! `terra-rt` process entrypoint.

use std::net::SocketAddr;
use std::time::Duration;

use anyhow::Context;
use clap::Parser;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;

use terra_core::net::TrustedProxies;
use terra_rt::{Limits, Sessions, Settings, serve};

#[derive(Debug, Parser)]
#[command(name = "terra-rt", about = "Terrastead realtime gateway")]
struct Cli {
    /// Postgres URL (`game.accounts.session_ver`).
    #[arg(long, env = "DATABASE_URL")]
    database_url: String,
    /// Core NATS URL.
    #[arg(long, env = "NATS_URL")]
    nats_url: String,
    /// HS256 secret shared with the API. At least 32 bytes.
    #[arg(long, env = "JWT_SECRET")]
    jwt_secret: String,
    /// HTTP listen address. The edge proxies `/rt` here.
    #[arg(long, env = "RT_BIND", default_value = "0.0.0.0:8081")]
    bind: SocketAddr,
    /// Prometheus listen address.
    #[arg(long, env = "RT_METRICS_BIND", default_value = "0.0.0.0:9100")]
    metrics_bind: SocketAddr,
    /// Comma-separated CIDRs of the edge proxies whose `X-Forwarded-For` is
    /// believed. Empty trusts none, so every client is its socket address.
    #[arg(long, env = "RT_TRUSTED_PROXIES", default_value = "")]
    trusted_proxies: String,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("build runtime")?;
    runtime.block_on(async_main(cli))
}

async fn async_main(cli: Cli) -> anyhow::Result<()> {
    let cancel = CancellationToken::new();
    let signal_cancel = cancel.clone();
    tokio::spawn(async move {
        if let Err(err) = shutdown_signal().await {
            tracing::error!(error = %err, "shutdown signal");
        }
        signal_cancel.cancel();
    });

    terra_rt::check_dev_secret(
        &cli.jwt_secret,
        std::env::var("TERRA_DEV").is_ok_and(|value| value == "1"),
    )?;
    let Some(pool) = connect_postgres(&cli.database_url, &cancel).await? else {
        tracing::info!("shutdown before postgres was ready");
        return Ok(());
    };
    let Some(nats) = connect_nats(&cli.nats_url, &cancel).await? else {
        tracing::info!("shutdown before nats was ready");
        return Ok(());
    };
    let trusted_proxies =
        TrustedProxies::parse(&cli.trusted_proxies).context("RT_TRUSTED_PROXIES")?;
    tracing::info!(trusted = %trusted_proxies, "trusted proxies");
    if trusted_proxies.is_empty() {
        tracing::warn!("RT_TRUSTED_PROXIES is empty: per-IP limits see only the socket peer");
    }
    let listener = TcpListener::bind(cli.bind)
        .await
        .with_context(|| format!("bind {}", cli.bind))?;
    serve(
        listener,
        Settings {
            sessions: Sessions::Postgres(pool),
            nats: Some(nats),
            jwt_secret: cli.jwt_secret,
            limits: Limits::default(),
            metrics: Some(cli.metrics_bind),
            trusted_proxies,
        },
        cancel,
    )
    .await
}

async fn connect_postgres(
    url: &str,
    cancel: &CancellationToken,
) -> anyhow::Result<Option<terra_db::Db>> {
    let mut delay = Duration::from_millis(200);
    loop {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        match terra_db::Db::connect(url, 4).await {
            Ok(db) => return Ok(Some(db)),
            Err(err) => {
                tracing::warn!(error = %err, "postgres connect failed");
                if !sleep_or_cancel(cancel, delay).await {
                    return Ok(None);
                }
                delay = (delay * 2).min(Duration::from_secs(5));
            }
        }
    }
}

async fn connect_nats(
    url: &str,
    cancel: &CancellationToken,
) -> anyhow::Result<Option<async_nats::Client>> {
    let mut delay = Duration::from_millis(200);
    loop {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        match async_nats::connect(url).await {
            Ok(client) => return Ok(Some(client)),
            Err(err) => {
                tracing::warn!(error = %err, "nats connect failed");
                if !sleep_or_cancel(cancel, delay).await {
                    return Ok(None);
                }
                delay = (delay * 2).min(Duration::from_secs(5));
            }
        }
    }
}

async fn sleep_or_cancel(cancel: &CancellationToken, delay: Duration) -> bool {
    tokio::select! {
        () = cancel.cancelled() => false,
        () = tokio::time::sleep(delay) => true,
    }
}

async fn shutdown_signal() -> anyhow::Result<()> {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .context("install sigterm handler")?;
        tokio::select! {
            result = ctrl_c => {
                result.context("ctrl-c")?;
            }
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        ctrl_c.await.context("ctrl-c")?;
    }
    Ok(())
}
