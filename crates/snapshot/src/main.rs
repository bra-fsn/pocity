//! `terra-snapshot` process.

use anyhow::Context;
use clap::Parser;

use terra_snapshot::service::{self, Service};

#[derive(Debug, Parser)]
#[command(name = "terra-snapshot", about = "Publish public city snapshots")]
struct Args {
    /// Export every active city and its tiles once, then exit.
    #[arg(long)]
    backfill: bool,
}

#[tokio::main]
async fn main() {
    if let Err(err) = Box::pin(run()).await {
        tracing::error!(error = %err, "snapshot publisher stopped");
        std::process::exit(1);
    }
}

async fn run() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let args = Args::parse();
    service::install_metrics().context("metrics")?;
    let mut service = Box::pin(Service::from_env()).await?;
    if let Err(err) = service.replay_events().await {
        tracing::warn!(error = %err, "event replay failed; rings start empty");
    }
    if args.backfill {
        let report = service.backfill().await?;
        tracing::info!(
            cities = report.cities,
            written = report.written,
            skipped = report.skipped,
            deleted = report.deleted,
            "backfill finished"
        );
        return Ok(());
    }
    service.subscribe().await?;
    service.run().await
}
