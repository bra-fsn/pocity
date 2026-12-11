//! Validate, render, diff, simulate, and publish the config bundle.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, anyhow};
use chrono::{DateTime, Utc};
use clap::{Parser, Subcommand};
use object_store::aws::AmazonS3Builder;
use object_store::path::Path as ObjectPath;
use object_store::{ObjectStoreExt, PutPayload};
use serde_json::Value;
use terra_core::cel::CompiledBundle;
use terra_core::config::{Bundle, Categories, check_schemas};
use terra_core::economy::sim::{self, EconomyStubError, SimScenario};
use terra_core::reality::RealitySnapshot;

#[derive(Debug, Parser)]
#[command(
    name = "configctl",
    about = "validate, simulate, and publish the terrastead config bundle"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Load the files, check JSON Schemas, and run bundle validation.
    Validate {
        /// Directory of YAML files and a `schema/` subdirectory.
        dir: PathBuf,
    },
    /// Print the merged bundle as JSON.
    Render {
        /// Directory of YAML files.
        dir: PathBuf,
    },
    /// Validate and publish to NATS KV and the private S3 bucket.
    Publish {
        /// Directory of YAML files.
        dir: PathBuf,
        /// RFC 3339 time when the bundle becomes effective. Defaults to now.
        #[arg(long)]
        effective_at: Option<String>,
    },
    /// Run the economy simulation. Until that module lands, this exits 0
    /// after reporting that simulation is not available.
    Simulate {
        /// Directory of YAML files.
        dir: PathBuf,
        /// Scenario city. The sample reality snapshot is the contract's Hungary row.
        #[arg(long, default_value = "budapest")]
        city: String,
        /// Game days to simulate.
        #[arg(long, default_value_t = 30)]
        days: u32,
    },
    /// Show differences between the local bundle and the published one.
    Diff {
        /// Directory of YAML files.
        dir: PathBuf,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();
    match Box::pin(run()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("configctl: {err:#}");
            ExitCode::from(1)
        }
    }
}

async fn run() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Validate { dir } => validate(&dir),
        Command::Render { dir } => render(&dir),
        Command::Publish { dir, effective_at } => {
            Box::pin(publish(&dir, effective_at.as_deref())).await
        }
        Command::Simulate { dir, city, days } => simulate(&dir, &city, days),
        Command::Diff { dir } => diff(&dir).await,
    }
}

fn validate(dir: &std::path::Path) -> anyhow::Result<()> {
    check_schemas(dir).context("json schema")?;
    let bundle = Bundle::load_dir(dir).context("load")?;
    let compiled = CompiledBundle::compile(&bundle).context("validate")?;
    println!("config ok");
    println!("files: {}", Bundle::file_stems().len());
    println!("professions: {}", bundle.professions.list.len());
    println!("categories: {}", Categories::ids().len());
    println!("expressions: {}", compiled.expression_count());
    Ok(())
}

fn render(dir: &std::path::Path) -> anyhow::Result<()> {
    let bundle = Bundle::load_dir(dir).context("load")?;
    println!("{}", bundle.to_merged_pretty().context("render")?);
    Ok(())
}

fn simulate(dir: &std::path::Path, city: &str, days: u32) -> anyhow::Result<()> {
    let bundle = Bundle::load_dir(dir).context("load")?;
    let compiled = CompiledBundle::compile(&bundle).context("validate")?;
    let scenario = SimScenario::new(city, days);
    let reality = RealitySnapshot::sample();
    match sim::run(&compiled, &reality, &scenario) {
        Ok(report) => {
            println!("{report}");
            Ok(())
        }
        Err(EconomyStubError::NotAvailable) => {
            println!("economy simulation not available");
            Ok(())
        }
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(2);
        }
    }
}

async fn publish(dir: &std::path::Path, effective_at: Option<&str>) -> anyhow::Result<()> {
    check_schemas(dir).context("json schema")?;
    let mut bundle = Bundle::load_dir(dir).context("load")?;
    CompiledBundle::compile(&bundle).context("validate")?;
    let when = match effective_at {
        Some(text) => DateTime::parse_from_rfc3339(text)
            .context("effective-at")?
            .with_timezone(&Utc),
        None => Utc::now(),
    };
    let client = nats_client().await?;
    let store = config_bucket(&client).await?;
    let version = next_version(&store).await?;
    bundle.set_publication(version, when);
    let bytes = bundle.to_kv_vec().context("encode")?;
    store
        .put("bundle", bytes::Bytes::from(bytes.clone()))
        .await
        .context("publish bundle")?;
    archive_s3(version, bytes).await?;
    println!("published config bundle {version}");
    Ok(())
}

async fn next_version(store: &async_nats::jetstream::kv::Store) -> anyhow::Result<u64> {
    let entry = store
        .entry("bundle")
        .await
        .context("read published bundle")?;
    let Some(entry) = entry else {
        return Ok(1);
    };
    let current = Bundle::from_kv_slice(entry.value.as_ref()).context("published bundle")?;
    store
        .put("bundle.prev", entry.value)
        .await
        .context("save bundle.prev")?;
    current
        .version
        .checked_add(1)
        .ok_or_else(|| anyhow!("bundle version overflow"))
}

async fn diff(dir: &std::path::Path) -> anyhow::Result<()> {
    let local = Bundle::load_dir(dir).context("load")?;
    let client = nats_client().await?;
    let store = config_bucket(&client).await?;
    let entry = store
        .entry("bundle")
        .await
        .context("read published bundle")?;
    let Some(entry) = entry else {
        println!("no published bundle");
        return Ok(());
    };
    let published = Bundle::from_kv_slice(entry.value.as_ref()).context("published bundle")?;
    let local_json = merged_json(&local)?;
    let published_json = merged_json(&published)?;
    let mut lines = Vec::new();
    diff_value("", &published_json, &local_json, &mut lines);
    if lines.is_empty() {
        println!("no differences");
    } else {
        for line in lines {
            println!("{line}");
        }
    }
    Ok(())
}

fn merged_json(bundle: &Bundle) -> anyhow::Result<Value> {
    let bytes = bundle.to_kv_vec().context("encode")?;
    let value: Value = serde_json::from_slice(&bytes).context("json")?;
    value
        .get("bundle")
        .cloned()
        .ok_or_else(|| anyhow!("published document has no bundle"))
}

fn diff_value(path: &str, published: &Value, local: &Value, out: &mut Vec<String>) {
    match (published, local) {
        (Value::Object(left), Value::Object(right)) => {
            let mut keys = left.keys().chain(right.keys()).collect::<Vec<_>>();
            keys.sort();
            keys.dedup();
            for key in keys {
                let child = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                match (left.get(key), right.get(key)) {
                    (Some(before), Some(after)) => diff_value(&child, before, after, out),
                    (Some(before), None) => out.push(format!("- {child}: {before}")),
                    (None, Some(after)) => out.push(format!("+ {child}: {after}")),
                    (None, None) => {}
                }
            }
        }
        (before, after) if before == after => {}
        (before, after) => out.push(format!("~ {path}: {before} -> {after}")),
    }
}

async fn nats_client() -> anyhow::Result<async_nats::Client> {
    let url = std::env::var("NATS_URL").context("set NATS_URL")?;
    async_nats::connect(url).await.context("connect nats")
}

async fn config_bucket(
    client: &async_nats::Client,
) -> anyhow::Result<async_nats::jetstream::kv::Store> {
    let context = async_nats::jetstream::new(client.clone());
    context
        .get_key_value("config")
        .await
        .context("open config bucket")
}

async fn archive_s3(version: u64, body: Vec<u8>) -> anyhow::Result<()> {
    let endpoint = std::env::var("S3_ENDPOINT").context("set S3_ENDPOINT")?;
    let region = std::env::var("S3_REGION").context("set S3_REGION")?;
    let access_key = std::env::var("S3_ACCESS_KEY_ID").context("set S3_ACCESS_KEY_ID")?;
    let secret = std::env::var("S3_SECRET_ACCESS_KEY").context("set S3_SECRET_ACCESS_KEY")?;
    let bucket = std::env::var("S3_BUCKET_PRIVATE").context("set S3_BUCKET_PRIVATE")?;
    let path_style = std::env::var("S3_FORCE_PATH_STYLE").unwrap_or_else(|_| String::from("true"));
    let mut builder = AmazonS3Builder::new()
        .with_endpoint(endpoint)
        .with_region(region)
        .with_bucket_name(bucket)
        .with_access_key_id(access_key)
        .with_secret_access_key(secret)
        .with_allow_http(true);
    if path_style == "true" || path_style == "1" {
        builder = builder.with_virtual_hosted_style_request(false);
    }
    let store = builder.build().context("s3 client")?;
    let key = ObjectPath::from(format!("config/bundles/{version}.json"));
    store
        .put(&key, PutPayload::from(body))
        .await
        .context("archive bundle")?;
    Ok(())
}
