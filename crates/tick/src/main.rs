//! `terra-tick` scheduler and worker.

#![allow(clippy::large_futures)]

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use clap::Parser;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;

use terra_tick::scheduler;
use terra_tick::store::Db;
use terra_tick::worker;

#[derive(Debug, Parser)]
#[command(name = "terra-tick")]
struct Args {
    /// `scheduler`, `worker`, or `all`.
    #[arg(long, value_enum, default_value = "all")]
    role: Role,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Role {
    Scheduler,
    Worker,
    All,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_tracing();
    let args = Args::parse();
    install_metrics()?;
    scheduler::describe_metrics();
    let cancel = shutdown_token();
    let database_url = std::env::var("DATABASE_URL").context("DATABASE_URL is unset")?;
    let nats_url = std::env::var("NATS_URL").context("NATS_URL is unset")?;
    let db = Arc::new(wait_for_schema(&database_url, &cancel).await?);
    let nats = wait_for_nats(&nats_url, &cancel).await?;
    let config = Arc::new(wait_for_config(&nats, &cancel).await?);
    let mut tasks = Vec::new();
    if matches!(args.role, Role::Scheduler | Role::All) {
        let db = Arc::clone(&db);
        let nats = nats.clone();
        let cancel = cancel.clone();
        tasks.push(tokio::spawn(async move {
            scheduler::run(db, nats, cancel).await
        }));
    }
    if matches!(args.role, Role::Worker | Role::All) {
        let db = Arc::clone(&db);
        let nats = nats.clone();
        let config = Arc::clone(&config);
        let cancel = cancel.clone();
        tasks.push(tokio::spawn(async move {
            worker::run(db, nats, config, cancel).await
        }));
    }
    cancel.cancelled().await;
    for task in tasks {
        match task.await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::error!(error = %err, "tick task stopped"),
            Err(err) => tracing::error!(error = %err, "tick task panicked"),
        }
    }
    Ok(())
}

fn init_tracing() {
    let json = std::env::var("LOG_FORMAT").ok().as_deref() == Some("json")
        || !std::io::IsTerminal::is_terminal(&std::io::stdout());
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    if json {
        builder.json().init();
    } else {
        builder.init();
    }
}

fn install_metrics() -> anyhow::Result<()> {
    metrics_exporter_prometheus::PrometheusBuilder::new()
        .with_http_listener(([0, 0, 0, 0], 9100))
        .install()
        .context("metrics listener on port 9100")?;
    Ok(())
}

fn shutdown_token() -> CancellationToken {
    let token = CancellationToken::new();
    let ctrl = token.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            ctrl.cancel();
        }
    });
    let term = token.clone();
    tokio::spawn(async move {
        let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        else {
            return;
        };
        signal.recv().await;
        term.cancel();
    });
    token
}

async fn wait_for_schema(url: &str, cancel: &CancellationToken) -> anyhow::Result<Db> {
    loop {
        if cancel.is_cancelled() {
            anyhow::bail!("shutdown before the schema was ready");
        }
        match Db::connect(url, 8).await {
            Ok(db) => match db.schema_ready().await {
                Ok(true) => return Ok(db),
                Ok(false) => tracing::info!("waiting for the game schema"),
                Err(err) => tracing::warn!(error = %err, "schema probe failed"),
            },
            Err(err) => tracing::warn!(error = %err, "database is not ready"),
        }
        tokio::select! {
            () = cancel.cancelled() => anyhow::bail!("shutdown before the schema was ready"),
            () = tokio::time::sleep(Duration::from_secs(2)) => {}
        }
    }
}

async fn wait_for_nats(
    url: &str,
    cancel: &CancellationToken,
) -> anyhow::Result<async_nats::Client> {
    loop {
        if cancel.is_cancelled() {
            anyhow::bail!("shutdown before nats was ready");
        }
        match async_nats::connect(url).await {
            Ok(client) => return Ok(client),
            Err(err) => tracing::warn!(error = %err, "nats is not ready"),
        }
        tokio::select! {
            () = cancel.cancelled() => anyhow::bail!("shutdown before nats was ready"),
            () = tokio::time::sleep(Duration::from_secs(2)) => {}
        }
    }
}

async fn wait_for_config(
    nats: &async_nats::Client,
    cancel: &CancellationToken,
) -> anyhow::Result<terra_core::config_watch::ConfigHandle> {
    loop {
        if cancel.is_cancelled() {
            anyhow::bail!("shutdown before the config bundle was ready");
        }
        match terra_core::config_watch::ConfigHandle::connect(nats, "config").await {
            Ok(handle) => return Ok(handle),
            Err(err) => tracing::warn!(error = %err, "config bundle is not ready"),
        }
        tokio::select! {
            () = cancel.cancelled() => anyhow::bail!("shutdown before the config bundle was ready"),
            () = tokio::time::sleep(Duration::from_secs(2)) => {}
        }
    }
}
