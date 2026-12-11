use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use skillgames::engine::{Config, Engine};
use skillgames::fairness::Seed;
use skillgames::money::Coins;
use skillgames::web::{App, router};

fn env_num<T: std::str::FromStr>(name: &str) -> Option<T> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let mut cfg = Config::default();
    if let Some(v) = env_num::<u32>("SG_CUT_BP") {
        cfg.cut_bp = v;
    }
    if let Some(v) = env_num::<u64>("SG_WINDOW_SECS") {
        cfg.window_ms = v * 1_000;
    }
    if let Some(v) = env_num::<usize>("SG_MIN_PLAYERS") {
        cfg.min_players = v;
    }
    if let Some(v) = env_num::<i64>("SG_DAILY_LOSS_CAP") {
        cfg.daily_loss_cap = Coins::whole(v);
    }
    let addr = std::env::var("SG_ADDR").unwrap_or_else(|_| "127.0.0.1:8095".into());

    let app = Arc::new(App::new(Engine::new(cfg, Box::new(Seed::random))));
    app.tick().context("initial tick")?;
    let ticker = Arc::clone(&app);
    tokio::spawn(async move {
        let mut iv = tokio::time::interval(Duration::from_secs(1));
        loop {
            iv.tick().await;
            if let Err(e) = ticker.tick() {
                tracing::error!(error = %e, "tick failed");
            }
        }
    });

    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    tracing::info!(%addr, "skill games hall open");
    axum::serve(listener, router(app))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .context("serve")
}
