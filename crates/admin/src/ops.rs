//! NATS, S3, config publication, and the admin gauges.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use futures::TryStreamExt;
use object_store::aws::AmazonS3Builder;
use object_store::path::Path as ObjectPath;
use object_store::{ObjectStore, ObjectStoreExt, PutPayload};
use serde_json::{Value, json};
use terra_core::cel::CompiledBundle;
use terra_core::config::{Bundle, SystemMessage};
use terra_core::config_watch::{CityLevers, put_city_levers};
use terra_core::domain::CityId;
use terra_core::economy::sim::{self, EconomyStubError, SimScenario};
use terra_core::reality::RealitySnapshot;
use tokio_util::sync::CancellationToken;

use crate::db::{self, CitySeed, DomainEvent};
use crate::error::ApiError;
use crate::state::AppState;

const DEFAULT_MESSAGES: [&str; 5] = [
    "maintenance_soon",
    "maintenance_done",
    "welcome_event",
    "server_restart",
    "economy_update",
];

/// Opens a `JetStream` key-value bucket.
///
/// # Errors
///
/// [`ApiError::unavailable`] when NATS or the bucket is missing.
pub async fn kv_bucket(
    client: &async_nats::Client,
    bucket: &str,
) -> Result<async_nats::jetstream::kv::Store, ApiError> {
    let context = async_nats::jetstream::new(client.clone());
    context
        .get_key_value(bucket)
        .await
        .map_err(|_| ApiError::unavailable("nats"))
}

/// Builds an S3 client from the shared endpoint variables.
///
/// # Errors
///
/// [`ApiError::unavailable`] when the endpoint or the bucket is unset.
pub fn s3_bucket(bucket: &str) -> Result<Arc<dyn ObjectStore>, ApiError> {
    let endpoint = std::env::var("S3_ENDPOINT").map_err(|_| ApiError::unavailable("s3"))?;
    let region = std::env::var("S3_REGION").unwrap_or_else(|_| String::from("eu-central-1"));
    let access = std::env::var("S3_ACCESS_KEY_ID").map_err(|_| ApiError::unavailable("s3"))?;
    let secret = std::env::var("S3_SECRET_ACCESS_KEY").map_err(|_| ApiError::unavailable("s3"))?;
    let path_style = std::env::var("S3_FORCE_PATH_STYLE").unwrap_or_else(|_| String::from("true"));
    let mut builder = AmazonS3Builder::new()
        .with_endpoint(endpoint)
        .with_region(region)
        .with_bucket_name(bucket)
        .with_access_key_id(access)
        .with_secret_access_key(secret)
        .with_allow_http(true);
    if path_style == "true" || path_style == "1" {
        builder = builder.with_virtual_hosted_style_request(false);
    }
    builder
        .build()
        .map_err(|_| ApiError::unavailable("s3"))
        .map(|store| Arc::new(store) as Arc<dyn ObjectStore>)
}

/// City-state defaults from the bundle, or the contract defaults.
pub fn city_seed(bundle: Option<&Bundle>) -> CitySeed {
    let Some(bundle) = bundle else {
        return CitySeed {
            property_tax_rate: 0.006,
            sales_tax_rate: 0.08,
            inactivity_n: 5,
            vacancy_rate: 0.05,
        };
    };
    let inactivity = i16::try_from(bundle.civic.levers.inactivity_n.default).unwrap_or(5);
    CitySeed {
        property_tax_rate: bundle.economy.default_taxes.property_rate_per_year,
        sales_tax_rate: bundle.economy.default_taxes.sales_rate,
        inactivity_n: inactivity,
        vacancy_rate: bundle.housing.vacancy.base_rate,
    }
}

/// System-message keys. An empty bundle list uses the contract default.
pub fn system_keys(bundle: Option<&Bundle>) -> Vec<String> {
    let Some(bundle) = bundle else {
        return DEFAULT_MESSAGES
            .iter()
            .map(|item| (*item).to_owned())
            .collect();
    };
    if bundle.bond.system_messages.is_empty() {
        return DEFAULT_MESSAGES
            .iter()
            .map(|item| (*item).to_owned())
            .collect();
    }
    bundle
        .bond
        .system_messages
        .iter()
        .copied()
        .filter_map(message_key)
        .collect()
}

fn message_key(message: SystemMessage) -> Option<String> {
    serde_json::to_value(message)
        .ok()?
        .as_str()
        .map(ToOwned::to_owned)
}

/// Sets one feature flag by its yaml name.
///
/// # Errors
///
/// [`ApiError::validation`] when the name is not a known flag.
pub fn set_flag(bundle: &mut Bundle, name: &str, value: bool) -> Result<(), ApiError> {
    let flags = &mut bundle.features.flags;
    match name {
        "banks" => flags.banks = value,
        "civic" => flags.civic = value,
        "hazards" => flags.hazards = value,
        "weather_demand" => flags.weather_demand = value,
        "friendships" => flags.friendships = value,
        "admin_test_hazards" => flags.admin_test_hazards = value,
        _ => return Err(ApiError::validation("name")),
    }
    Ok(())
}

/// Flag names and values.
#[must_use]
pub fn flag_list(bundle: &Bundle) -> Value {
    let flags = &bundle.features.flags;
    json!({
        "banks": flags.banks,
        "civic": flags.civic,
        "hazards": flags.hazards,
        "weather_demand": flags.weather_demand,
        "friendships": flags.friendships,
        "admin_test_hazards": flags.admin_test_hazards,
    })
}

/// The published bundle, or the files in `CONFIG_DIR` (default `config`).
///
/// # Errors
///
/// [`ApiError::unavailable`] when neither source can be read.
pub async fn load_bundle(state: &AppState) -> Result<Bundle, ApiError> {
    if let Some(client) = &state.nats
        && let Ok(store) = kv_bucket(client, "config").await
        && let Ok(Some(entry)) = store.entry("bundle").await
        && let Ok(bundle) = Bundle::from_kv_slice(entry.value.as_ref())
    {
        return Ok(bundle);
    }
    let dir = std::env::var("CONFIG_DIR").unwrap_or_else(|_| String::from("config"));
    Bundle::load_dir(dir).map_err(|_| ApiError::unavailable("config"))
}

/// Publishes `bundle` as the next version and archives it.
///
/// # Errors
///
/// [`ApiError`] when validation, NATS, or S3 fails.
pub async fn publish_bundle(state: &AppState, bundle: &mut Bundle) -> Result<u64, ApiError> {
    let client = state
        .nats
        .as_ref()
        .ok_or_else(|| ApiError::unavailable("nats"))?;
    let store = kv_bucket(client, "config").await?;
    let version = next_version(&store).await?;
    bundle.set_publication(version, Utc::now());
    bundle
        .validate()
        .map_err(|_| ApiError::validation("bundle"))?;
    let bytes = bundle
        .to_kv_vec()
        .map_err(|_| ApiError::validation("bundle"))?;
    store
        .put("bundle", bytes::Bytes::from(bytes.clone()))
        .await
        .map_err(|_| ApiError::unavailable("nats"))?;
    if let Some(private) = &state.private_store {
        let key = ObjectPath::from(format!("config/bundles/{version}.json"));
        private
            .put(&key, PutPayload::from(bytes))
            .await
            .map_err(|_| ApiError::unavailable("s3"))?;
    } else {
        tracing::error!(version, "config bundle was published without an s3 archive");
    }
    metrics::gauge!("terra_config_version").set(version_f64(version));
    Ok(version)
}

async fn next_version(store: &async_nats::jetstream::kv::Store) -> Result<u64, ApiError> {
    let entry = store
        .entry("bundle")
        .await
        .map_err(|_| ApiError::unavailable("nats"))?;
    let Some(entry) = entry else {
        return Ok(1);
    };
    let current =
        Bundle::from_kv_slice(entry.value.as_ref()).map_err(|_| ApiError::validation("bundle"))?;
    store
        .put("bundle.prev", entry.value)
        .await
        .map_err(|_| ApiError::unavailable("nats"))?;
    current
        .version
        .checked_add(1)
        .ok_or_else(|| ApiError::validation("version"))
}

/// Loads one archived bundle. Version `0` means the live KV document.
///
/// # Errors
///
/// [`ApiError`] when the object or the document is missing.
pub async fn archived_bundle(state: &AppState, version: u64) -> Result<Bundle, ApiError> {
    if version == 0 {
        return load_bundle(state).await;
    }
    let private = state
        .private_store
        .as_ref()
        .ok_or_else(|| ApiError::unavailable("s3"))?;
    let key = ObjectPath::from(format!("config/bundles/{version}.json"));
    let got = private.get(&key).await.map_err(|_| ApiError::not_found())?;
    let bytes = got.bytes().await.map_err(|_| ApiError::unavailable("s3"))?;
    Bundle::from_kv_slice(&bytes).map_err(|_| ApiError::validation("bundle"))
}

/// Object keys under `config/bundles/`.
///
/// # Errors
///
/// [`ApiError::unavailable`] when S3 cannot be listed.
pub async fn bundle_history(state: &AppState) -> Result<Vec<u64>, ApiError> {
    let private = state
        .private_store
        .as_ref()
        .ok_or_else(|| ApiError::unavailable("s3"))?;
    let prefix = ObjectPath::from("config/bundles/");
    let mut listed = private.list(Some(&prefix));
    let mut versions = Vec::new();
    while let Some(item) = listed
        .try_next()
        .await
        .map_err(|_| ApiError::unavailable("s3"))?
    {
        if let Some(version) = item
            .location
            .filename()
            .and_then(|name| name.strip_suffix(".json"))
            .and_then(|text| text.parse().ok())
        {
            versions.push(version);
        }
    }
    versions.sort_unstable();
    Ok(versions)
}

/// Line diff of two merged bundles.
pub fn diff_bundles(before: &Bundle, after: &Bundle) -> Result<Vec<String>, ApiError> {
    let published = merged(before)?;
    let local = merged(after)?;
    let mut lines = Vec::new();
    diff_value("", &published, &local, &mut lines);
    Ok(lines)
}

fn merged(bundle: &Bundle) -> Result<Value, ApiError> {
    let bytes = bundle
        .to_kv_vec()
        .map_err(|_| ApiError::validation("bundle"))?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| ApiError::validation("bundle"))?;
    value
        .get("bundle")
        .cloned()
        .ok_or_else(|| ApiError::validation("bundle"))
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

/// Writes or deletes `admin.tick_paused` in the config bucket.
///
/// # Errors
///
/// [`ApiError::unavailable`] when NATS is down.
pub async fn set_tick_paused(state: &AppState, paused: bool) -> Result<(), ApiError> {
    let client = state
        .nats
        .as_ref()
        .ok_or_else(|| ApiError::unavailable("nats"))?;
    let store = kv_bucket(client, "config").await?;
    if paused {
        store
            .put("admin.tick_paused", bytes::Bytes::from_static(b"true"))
            .await
            .map_err(|_| ApiError::unavailable("nats"))?;
    } else if store.delete("admin.tick_paused").await.is_err() {
        tracing::warn!("admin.tick_paused was already absent");
    }
    Ok(())
}

/// Reads the pause flag. Missing means running.
pub async fn tick_paused(state: &AppState) -> bool {
    let Some(client) = &state.nats else {
        return false;
    };
    let Ok(store) = kv_bucket(client, "config").await else {
        return false;
    };
    store
        .entry("admin.tick_paused")
        .await
        .ok()
        .flatten()
        .is_some_and(|entry| entry.value.as_ref() == b"true")
}

/// Pending messages on the tick consumer, when the stream exists.
pub async fn tick_queue_depth(state: &AppState) -> Option<u64> {
    let client = state.nats.as_ref()?;
    let context = async_nats::jetstream::new(client.clone());
    let stream = context.get_stream("TICK").await.ok()?;
    let info = stream.consumer_info("tick-workers").await.ok()?;
    Some(info.num_pending)
}

/// Writes the city overlay from the levers JSON returned by SQL.
///
/// # Errors
///
/// [`ApiError`] when the JSON is not [`CityLevers`] or NATS rejects the write.
pub async fn publish_levers(
    state: &AppState,
    city_id: i64,
    levers: &Value,
) -> Result<u64, ApiError> {
    let client = state
        .nats
        .as_ref()
        .ok_or_else(|| ApiError::unavailable("nats"))?;
    let levers: CityLevers =
        serde_json::from_value(levers.clone()).map_err(|_| ApiError::validation("levers"))?;
    put_city_levers(client, CityId::new(city_id), &levers)
        .await
        .map_err(|_| ApiError::unavailable("nats"))
}

/// Publishes domain events. Failures are logged and returned as text.
pub async fn publish_events(state: &AppState, events: &[DomainEvent]) -> Result<(), String> {
    let Some(client) = &state.nats else {
        return Err(String::from("nats"));
    };
    let context = async_nats::jetstream::new(client.clone());
    for event in events {
        let bytes = serde_json::to_vec(&event.payload).map_err(|err| err.to_string())?;
        let payload = bytes::Bytes::from(bytes);
        if event.jetstream {
            context
                .publish(event.subject.clone(), payload)
                .await
                .map_err(|err| err.to_string())?
                .await
                .map_err(|err| err.to_string())?;
        } else {
            client
                .publish(event.subject.clone(), payload)
                .await
                .map_err(|err| err.to_string())?;
        }
    }
    Ok(())
}

/// Core NATS publish used for `admin.reality.refresh` and `admin.weather.run`.
///
/// # Errors
///
/// [`ApiError::unavailable`] when NATS is down.
pub async fn publish_core(
    state: &AppState,
    subject: &str,
    payload: &Value,
) -> Result<(), ApiError> {
    let client = state
        .nats
        .as_ref()
        .ok_or_else(|| ApiError::unavailable("nats"))?;
    let bytes = serde_json::to_vec(payload).map_err(|_| ApiError::internal())?;
    client
        .publish(subject.to_owned(), bytes::Bytes::from(bytes))
        .await
        .map_err(|_| ApiError::unavailable("nats"))?;
    Ok(())
}

/// In-process economy simulation. A stub is a successful report.
///
/// # Errors
///
/// [`ApiError::validation`] when the bundle does not compile, or
/// [`ApiError::conflict`] when the report exceeds simulation bounds.
pub fn simulate(
    bundle: &Bundle,
    reality: &RealitySnapshot,
    city: &str,
    days: u32,
) -> Result<Value, ApiError> {
    let compiled = CompiledBundle::compile(bundle).map_err(|_| ApiError::validation("bundle"))?;
    let scenario = SimScenario::new(city, days);
    match sim::run(&compiled, reality, &scenario) {
        Ok(report) => Ok(json!({"ok": true, "report": report.to_string()})),
        Err(EconomyStubError::NotAvailable) => Ok(json!({
            "ok": true,
            "report": "economy simulation is not available",
        })),
        Err(EconomyStubError::Bounds(_)) => Err(ApiError::conflict("sim_bounds")),
        Err(EconomyStubError::Scenario(_)) => Err(ApiError::validation("scenario")),
        Err(EconomyStubError::Failed(_)) => Err(ApiError::conflict("sim_failed")),
    }
}

/// Samples gauges every 30 seconds and mirrors audit JSONL every 6 hours.
pub fn spawn_background(state: AppState, cancel: CancellationToken) {
    tokio::spawn(async move {
        let mut gauges = tokio::time::interval(Duration::from_secs(30));
        let mut mirror = tokio::time::interval(Duration::from_hours(6));
        loop {
            tokio::select! {
                () = cancel.cancelled() => break,
                _ = gauges.tick() => sample_gauges(&state).await,
                _ = mirror.tick() => mirror_audit(&state).await,
            }
        }
    });
}

async fn sample_gauges(state: &AppState) {
    if let Ok((supply, delta)) = db::supply_window(&state.pool).await {
        let bound = load_bundle(state).await.ok().map_or(0.03, |bundle| {
            bundle.features.sim_bounds.max_supply_drift_per_day
        });
        let prior = supply.saturating_sub(delta);
        #[allow(clippy::cast_precision_loss)]
        let ratio = if prior == 0 {
            0.0
        } else {
            (delta.unsigned_abs() as f64) / (prior.unsigned_abs() as f64)
        };
        let over = if ratio > bound { 1.0 } else { 0.0 };
        metrics::gauge!("terra_coin_supply_drift_over_bound").set(over);
    }
    let lag = match db::last_done_tick(&state.pool).await {
        Ok(Some(hour)) => {
            let seconds = state
                .clock
                .now()
                .signed_duration_since(hour)
                .num_seconds()
                .max(0);
            #[allow(clippy::cast_precision_loss)]
            {
                seconds as f64 / 3600.0
            }
        }
        _ => 0.0,
    };
    metrics::gauge!("terra_tick_lag_game_hours").set(lag);
    let reality = db::reality_age_seconds(&state.pool)
        .await
        .ok()
        .flatten()
        .map_or(1.0e12, |seconds| {
            #[allow(clippy::cast_precision_loss)]
            {
                seconds.max(0) as f64
            }
        });
    metrics::gauge!("terra_reality_snapshot_age_seconds").set(reality);
    metrics::gauge!("terra_weather_manifest_age_seconds").set(weather_age(state).await);
    if let Ok(bundle) = load_bundle(state).await {
        metrics::gauge!("terra_config_version").set(version_f64(bundle.version));
    }
    if let Ok(failed) = db::failed_ticks(&state.pool).await {
        #[allow(clippy::cast_precision_loss)]
        metrics::gauge!("terra_tick_jobs_failed").set(failed as f64);
    }
}

async fn weather_age(state: &AppState) -> f64 {
    let Some(store) = &state.world_store else {
        return 1.0e12;
    };
    let path = ObjectPath::from("wx/latest.json");
    let Ok(got) = store.get(&path).await else {
        return 1.0e12;
    };
    let Ok(bytes) = got.bytes().await else {
        return 1.0e12;
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return 1.0e12;
    };
    let Some(cycle) = value.get("cycle").and_then(Value::as_str) else {
        return 1.0e12;
    };
    let Some(when) = parse_cycle(cycle) else {
        return 1.0e12;
    };
    #[allow(clippy::cast_precision_loss)]
    {
        Utc::now().signed_duration_since(when).num_seconds().max(0) as f64
    }
}

fn parse_cycle(cycle: &str) -> Option<DateTime<Utc>> {
    if let Ok(parsed) = DateTime::parse_from_rfc3339(cycle) {
        return Some(parsed.with_timezone(&Utc));
    }
    let body = cycle.strip_suffix('Z')?;
    let candidate = format!("{body}:00:00Z");
    DateTime::parse_from_rfc3339(&candidate)
        .ok()
        .map(|parsed| parsed.with_timezone(&Utc))
}

async fn mirror_audit(state: &AppState) {
    let Some(store) = &state.private_store else {
        return;
    };
    let today = Utc::now().date_naive();
    let days = [today - TimeDelta::days(1), today];
    for day in days {
        let Ok(body) = db::audit_day_jsonl(&state.pool, day).await else {
            tracing::warn!("audit mirror query failed");
            continue;
        };
        let key = ObjectPath::from(format!(
            "audit/{}/{}/{:02}.jsonl",
            day.format("%Y"),
            day.format("%m"),
            day.format("%d")
        ));
        if store
            .put(&key, PutPayload::from(body.into_bytes()))
            .await
            .is_err()
        {
            tracing::error!("audit mirror upload failed");
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn version_f64(version: u64) -> f64 {
    version as f64
}

/// Game hours from `from` through `to`, at most 48.
///
/// # Errors
///
/// [`ApiError::validation`] when the range is inverted or longer than 48 hours.
pub fn hour_range(from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<DateTime<Utc>>, ApiError> {
    if to < from {
        return Err(ApiError::validation("to"));
    }
    let mut hours = Vec::new();
    let mut cursor = from;
    for _ in 0..48 {
        hours.push(cursor);
        if cursor >= to {
            return Ok(hours);
        }
        cursor += TimeDelta::hours(1);
    }
    Err(ApiError::validation("range"))
}

/// Latest reality document for a country, or the built-in sample.
pub async fn reality_for(state: &AppState, country: &str) -> (RealitySnapshot, bool) {
    let Ok(document) = db::reality_country(&state.pool, country).await else {
        return (RealitySnapshot::sample(), false);
    };
    let Some(data) = document.pointer("/versions/0/data") else {
        return (RealitySnapshot::sample(), false);
    };
    serde_json::from_value(data.clone()).map_or((RealitySnapshot::sample(), false), |snapshot| {
        (snapshot, true)
    })
}

/// Reads `wx/latest.json` for the pipelines screen.
pub async fn weather_manifest(state: &AppState) -> Value {
    let age = weather_age(state).await;
    let Some(store) = &state.world_store else {
        return json!({"age_seconds": age, "present": false});
    };
    let path = ObjectPath::from("wx/latest.json");
    let Ok(got) = store.get(&path).await else {
        return json!({"age_seconds": age, "present": false});
    };
    let Ok(bytes) = got.bytes().await else {
        return json!({"age_seconds": age, "present": false});
    };
    let value = serde_json::from_slice::<Value>(&bytes).unwrap_or_else(|_| json!({}));
    json!({"age_seconds": age, "present": true, "manifest": value})
}

/// Basemap manifest on the world bucket.
pub async fn tiles_manifest(state: &AppState) -> Value {
    let Some(store) = &state.world_store else {
        return json!({"present": false});
    };
    let path = ObjectPath::from("tiles/manifest.json");
    let Ok(got) = store.get(&path).await else {
        return json!({"present": false});
    };
    let Ok(bytes) = got.bytes().await else {
        return json!({"present": false});
    };
    serde_json::from_slice::<Value>(&bytes).unwrap_or_else(|_| json!({"present": false}))
}
