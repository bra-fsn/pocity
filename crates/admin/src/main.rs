//! Operator console. `terra-admin hash-password` prints an argon2id PHC string.
//! The default command serves HTTP on port 8082 and metrics on port 9100.

mod act;
mod auth;
mod db;
mod error;
mod gate;
mod names;
mod ops;
mod routes;
mod state;

use std::sync::{Arc, Mutex};

use anyhow::Context;
use clap::{Parser, Subcommand};
use metrics_exporter_prometheus::PrometheusBuilder;
use sqlx::postgres::PgPoolOptions;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;

use crate::state::{AppState, AuthGate, HealthUrls};

#[derive(Debug, Parser)]
#[command(name = "terra-admin")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Read a password from stdin and print an argon2id PHC string.
    HashPassword,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    if matches!(cli.command, Some(Command::HashPassword)) {
        return hash_password();
    }
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(EnvFilter::from_default_env())
        .with_current_span(false)
        .with_span_list(false)
        .init();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(serve())
}

fn hash_password() -> anyhow::Result<()> {
    let password =
        rpassword::prompt_password("password: ").or_else(|_| rpassword::read_password())?;
    let password = password.trim_end_matches(['\r', '\n']);
    if password.is_empty() {
        anyhow::bail!("empty password");
    }
    let hash = auth::hash_password(password).map_err(|err| anyhow::anyhow!(err))?;
    println!("{hash}");
    Ok(())
}

async fn serve() -> anyhow::Result<()> {
    let database_url = std::env::var("DATABASE_URL").context("set DATABASE_URL")?;
    let users = auth::parse_admin_users(&std::env::var("ADMIN_USERS").unwrap_or_default())
        .map_err(|err| anyhow::anyhow!(err))?;
    let allow = auth::Allowlist::parse(&std::env::var("ADMIN_IP_ALLOWLIST").unwrap_or_default())
        .map_err(|err| anyhow::anyhow!(err))?;
    // No default: forwarded headers are believed only from the proxies listed
    // here (the edge). Unset or empty trusts none.
    let trusted_proxies =
        auth::TrustedProxies::from_env("ADMIN_TRUSTED_PROXIES").context("ADMIN_TRUSTED_PROXIES")?;
    tracing::info!(trusted = %trusted_proxies, "admin trusted proxies");
    if trusted_proxies.is_empty() {
        tracing::warn!(
            "ADMIN_TRUSTED_PROXIES is empty: the allowlist and lockouts see only the socket peer, \
             which behind the edge is the edge itself"
        );
    }
    let dummy_phc = auth::hash_password(&uuid::Uuid::now_v7().to_string())
        .map_err(|err| anyhow::anyhow!(err))?;
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect(&database_url)
        .await
        .context("postgres")?;
    let nats = match std::env::var("NATS_URL") {
        Ok(url) => match async_nats::connect(url).await {
            Ok(client) => Some(client),
            Err(err) => {
                tracing::warn!(error = %err, "nats is unavailable; mutations that publish will fail");
                None
            }
        },
        Err(_) => None,
    };
    let private_store = std::env::var("S3_BUCKET_PRIVATE")
        .ok()
        .and_then(|bucket| ops::s3_bucket(&bucket).ok());
    let world_store = std::env::var("S3_BUCKET_WORLD")
        .ok()
        .and_then(|bucket| ops::s3_bucket(&bucket).ok());
    let state = AppState {
        pool,
        nats,
        private_store,
        world_store,
        auth: Arc::new(AuthGate {
            users,
            dummy_phc,
            trusted_proxies,
            allow,
            lockouts: Mutex::new(auth::Lockouts::default()),
            cache: Mutex::new(Vec::new()),
        }),
        clock: terra_core::clock::GameClock::from_env().context("game clock")?,
        http: reqwest::Client::builder().build().context("http")?,
        alert_webhook: std::env::var("ALERT_WEBHOOK_URL")
            .ok()
            .filter(|value| !value.is_empty()),
        alert_token: std::env::var("ALERT_INTERNAL_TOKEN")
            .ok()
            .filter(|value| !value.is_empty()),
        health: HealthUrls {
            api: env_or("ADMIN_API_HEALTH_URL", "http://api:8080/api/v1/health"),
            rt: env_or("ADMIN_RT_HEALTH_URL", "http://rt:8081/health"),
            tick: env_or("ADMIN_TICK_HEALTH_URL", "http://tick:9100/metrics"),
            snapshot: env_or("ADMIN_SNAPSHOT_HEALTH_URL", "http://snapshot:9100/metrics"),
        },
    };
    let handle = PrometheusBuilder::new()
        .install_recorder()
        .context("metrics")?;
    let cancel = CancellationToken::new();
    ops::spawn_background(state.clone(), cancel.clone());
    let shutdown = cancel.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        shutdown.cancel();
    });
    routes::serve(state, handle, cancel).await
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}
