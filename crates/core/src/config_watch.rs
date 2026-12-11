//! Hot-reloaded config from the NATS KV buckets `config` and `config_city`.
//!
//! [`ConfigHandle::connect`] loads `bundle`, compiles it, and watches the
//! key. A payload that fails to parse or validate is logged and ignored.
//! A bundle whose `effective_at` is in the future stays off to the side
//! until that instant; `bundle.prev` keeps the previous document, which
//! is what a restart uses in the meantime.
//!
//! The `terra_config_version` gauge follows the bundle that is actually
//! in use.

// The published bundle is a large value. The watch futures hold one copy
// for a single long-lived task, which is the point of the handle.
#![allow(clippy::large_futures)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use arc_swap::ArcSwap;
use async_nats::jetstream::{self, kv};
use bytes::Bytes;
use chrono::{DateTime, Utc};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

use crate::cel::CompiledBundle;
use crate::config::Bundle;
use crate::domain::CityId;

/// The city-overlay bucket written by [`put_city_levers`].
pub const CITY_BUCKET: &str = "config_city";

/// A running view of the published bundle and per-city levers.
pub struct ConfigHandle {
    inner: Arc<Inner>,
    cancel: CancellationToken,
}

struct Inner {
    current: ArcSwap<CompiledBundle>,
    cities: ArcSwap<BTreeMap<i64, CityOverlay>>,
    generation: AtomicU64,
    cancel: CancellationToken,
}

/// Levers stored under `config_city` / `<city_id>`.
///
/// Shapes match `game.city_state`: zoning is land-use or district to
/// allowed categories, and budget is item to share.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CityLevers {
    /// Property tax as a fraction of value per year.
    pub property_tax_rate: f64,
    /// Sales tax as a fraction of revenue.
    pub sales_tax_rate: f64,
    /// Land-use or district to the categories allowed there.
    pub zoning: BTreeMap<String, Vec<String>>,
    /// Missed votes before a councillor is removed.
    pub inactivity_n: u32,
    /// Budget shares. The configured items should sum to 1.
    pub budget: BTreeMap<String, f64>,
}

/// One `config_city` value: `{version, levers}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CityOverlay {
    /// Monotonic version. [`put_city_levers`] returns the new one.
    pub version: u64,
    /// Levers in force for the city.
    pub levers: CityLevers,
}

/// A watch or a publish of city levers failed.
#[derive(Debug, Error)]
pub enum ConfigWatchError {
    /// The NATS client or `JetStream` call failed.
    #[error("nats: {0}")]
    Nats(String),
    /// The bucket has no bundle that is already effective.
    #[error("no effective config bundle")]
    Empty,
    /// A city overlay could not be encoded.
    #[error("city levers: {0}")]
    Levers(String),
}

impl ConfigHandle {
    /// Loads `bundle` from `bucket` (normally `"config"`) and watches it.
    ///
    /// City levers come from [`CITY_BUCKET`].
    ///
    /// # Errors
    ///
    /// [`ConfigWatchError`] when NATS is unreachable, a bucket is missing,
    /// or no bundle is effective yet.
    pub async fn connect(
        nats: &async_nats::Client,
        bucket: &str,
    ) -> Result<Self, ConfigWatchError> {
        Self::connect_buckets(nats, bucket, CITY_BUCKET).await
    }

    /// Same as [`Self::connect`], with an explicit city-overlay bucket.
    ///
    /// Tests use a private bucket so they do not write the shared
    /// `config_city` keyspace. Production code calls [`Self::connect`].
    ///
    /// # Errors
    ///
    /// [`ConfigWatchError`] when NATS is unreachable or no bundle is effective.
    pub async fn connect_buckets(
        nats: &async_nats::Client,
        bundle_bucket: &str,
        city_bucket: &str,
    ) -> Result<Self, ConfigWatchError> {
        let js = jetstream::new(nats.clone());
        let bundles = js
            .get_key_value(bundle_bucket)
            .await
            .map_err(|err| ConfigWatchError::Nats(err.to_string()))?;
        let cities_kv = js
            .get_key_value(city_bucket)
            .await
            .map_err(|err| ConfigWatchError::Nats(err.to_string()))?;

        let initial = load_effective(&bundles).await?;
        let compiled = compile_or_bust(&initial)?;
        record_version(compiled.version());

        let city_map = load_cities(&cities_kv).await?;
        let cancel = CancellationToken::new();
        let inner = Arc::new(Inner {
            current: ArcSwap::from_pointee(compiled),
            cities: ArcSwap::from(Arc::new(city_map)),
            generation: AtomicU64::new(0),
            cancel: cancel.clone(),
        });

        spawn_bundle_watch(inner.clone(), bundles, cancel.clone());
        spawn_city_watch(inner.clone(), cities_kv, cancel.clone());

        Ok(Self { inner, cancel })
    }

    /// The bundle services should read.
    #[must_use]
    pub fn current(&self) -> Arc<CompiledBundle> {
        self.inner.current.load_full()
    }

    /// Version of [`Self::current`].
    #[must_use]
    pub fn version(&self) -> u64 {
        self.current().version()
    }

    /// Levers for `city_id`, if a council has published any.
    #[must_use]
    pub fn city_levers(&self, city_id: CityId) -> Option<CityLevers> {
        self.inner
            .cities
            .load()
            .get(&city_id.get())
            .map(|overlay| overlay.levers.clone())
    }
}

impl Drop for ConfigHandle {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Writes `{version: previous + 1, levers}` to `config_city` / `<city_id>`.
///
/// The first write uses version 1. A concurrent update is retried.
///
/// # Errors
///
/// [`ConfigWatchError`] when the bucket is missing or the write keeps conflicting.
pub async fn put_city_levers(
    nats: &async_nats::Client,
    city_id: CityId,
    levers: &CityLevers,
) -> Result<u64, ConfigWatchError> {
    let js = jetstream::new(nats.clone());
    let store = js
        .get_key_value(CITY_BUCKET)
        .await
        .map_err(|err| ConfigWatchError::Nats(err.to_string()))?;
    let key = city_id.to_string();
    for _ in 0..5 {
        let entry = store
            .entry(key.as_str())
            .await
            .map_err(|err| ConfigWatchError::Nats(err.to_string()))?;
        if let Some(current) = entry {
            let parsed: CityOverlay = serde_json::from_slice(current.value.as_ref())
                .map_err(|err| ConfigWatchError::Levers(err.to_string()))?;
            let version = parsed.version.saturating_add(1);
            let next = CityOverlay {
                version,
                levers: levers.clone(),
            };
            let bytes = serde_json::to_vec(&next)
                .map_err(|err| ConfigWatchError::Levers(err.to_string()))?;
            match store
                .update(key.as_str(), Bytes::from(bytes), current.revision)
                .await
            {
                Ok(_revision) => return Ok(version),
                Err(err) => {
                    tracing::debug!(error = %err, "city lever update conflicted; retrying");
                }
            }
        } else {
            let next = CityOverlay {
                version: 1,
                levers: levers.clone(),
            };
            let bytes = serde_json::to_vec(&next)
                .map_err(|err| ConfigWatchError::Levers(err.to_string()))?;
            match store.create(key.as_str(), Bytes::from(bytes)).await {
                Ok(_revision) => return Ok(1),
                Err(err) => {
                    tracing::debug!(error = %err, "city lever create conflicted; retrying");
                }
            }
        }
    }
    Err(ConfigWatchError::Levers(String::from(
        "could not write city levers",
    )))
}

async fn load_effective(store: &kv::Store) -> Result<Bundle, ConfigWatchError> {
    let current = read_bundle(store, "bundle").await?;
    let Some(bundle) = current else {
        return Err(ConfigWatchError::Empty);
    };
    if is_effective(&bundle, Utc::now()) {
        return Ok(bundle);
    }
    if let Some(previous) = read_bundle(store, "bundle.prev").await?
        && is_effective(&previous, Utc::now())
    {
        tracing::info!(
            version = bundle.version,
            effective_at = %bundle.effective_at,
            "config bundle is not effective yet; using bundle.prev"
        );
        return Ok(previous);
    }
    let wait = bundle
        .effective_at
        .signed_duration_since(Utc::now())
        .to_std()
        .unwrap_or(Duration::ZERO);
    tracing::info!(
        version = bundle.version,
        effective_at = %bundle.effective_at,
        "waiting for config bundle to become effective"
    );
    tokio::time::sleep(wait).await;
    read_bundle(store, "bundle")
        .await?
        .filter(|candidate| is_effective(candidate, Utc::now()))
        .ok_or(ConfigWatchError::Empty)
}

async fn read_bundle(store: &kv::Store, key: &str) -> Result<Option<Bundle>, ConfigWatchError> {
    let entry = store
        .entry(key)
        .await
        .map_err(|err| ConfigWatchError::Nats(err.to_string()))?;
    let Some(entry) = entry else {
        return Ok(None);
    };
    if !is_put(entry.operation) {
        return Ok(None);
    }
    match Bundle::from_kv_slice(entry.value.as_ref()) {
        Ok(bundle) => Ok(Some(bundle)),
        Err(err) => {
            tracing::warn!(key, error = %err, "ignoring invalid config bundle");
            Ok(None)
        }
    }
}

fn compile_or_bust(bundle: &Bundle) -> Result<CompiledBundle, ConfigWatchError> {
    CompiledBundle::compile(bundle).map_err(|err| {
        tracing::warn!(version = bundle.version, error = %err, "config bundle failed validation");
        ConfigWatchError::Empty
    })
}

fn is_effective(bundle: &Bundle, now: DateTime<Utc>) -> bool {
    bundle.effective_at <= now
}

fn is_put(operation: kv::Operation) -> bool {
    matches!(operation, kv::Operation::Put)
}

async fn load_cities(store: &kv::Store) -> Result<BTreeMap<i64, CityOverlay>, ConfigWatchError> {
    let mut keys = store
        .keys()
        .await
        .map_err(|err| ConfigWatchError::Nats(err.to_string()))?;
    let mut map = BTreeMap::new();
    while let Some(key) = keys.next().await {
        let key = key.map_err(|err| ConfigWatchError::Nats(err.to_string()))?;
        let Ok(city_id) = key.parse::<i64>() else {
            continue;
        };
        let Some(entry) = store
            .entry(key.as_str())
            .await
            .map_err(|err| ConfigWatchError::Nats(err.to_string()))?
        else {
            continue;
        };
        if !is_put(entry.operation) {
            continue;
        }
        match serde_json::from_slice::<CityOverlay>(entry.value.as_ref()) {
            Ok(overlay) => {
                map.insert(city_id, overlay);
            }
            Err(err) => {
                tracing::warn!(key, error = %err, "ignoring invalid city levers");
            }
        }
    }
    Ok(map)
}

fn spawn_bundle_watch(inner: Arc<Inner>, store: kv::Store, cancel: CancellationToken) {
    tokio::spawn(async move {
        let mut watch = match store.watch("bundle").await {
            Ok(watch) => watch,
            Err(err) => {
                tracing::error!(error = %err, "config bundle watch failed to start");
                return;
            }
        };
        loop {
            tokio::select! {
                () = cancel.cancelled() => break,
                next = watch.next() => {
                    match next {
                        None => break,
                        Some(Err(err)) => {
                            tracing::warn!(error = %err, "config bundle watch error");
                        }
                        Some(Ok(entry)) => {
                            if is_put(entry.operation) {
                                consider_bundle(&inner, entry.value.as_ref());
                            }
                        }
                    }
                }
            }
        }
    });
}

fn consider_bundle(inner: &Arc<Inner>, bytes: &[u8]) {
    let bundle = match Bundle::from_kv_slice(bytes) {
        Ok(bundle) => bundle,
        Err(err) => {
            tracing::warn!(error = %err, "ignoring invalid config bundle");
            return;
        }
    };
    let compiled = match CompiledBundle::compile(&bundle) {
        Ok(compiled) => compiled,
        Err(err) => {
            tracing::warn!(
                version = bundle.version,
                error = %err,
                "ignoring invalid config bundle"
            );
            return;
        }
    };
    if !is_effective(compiled.bundle(), Utc::now()) {
        schedule(inner, compiled);
        return;
    }
    // A newer immediate bundle cancels a bundle that was waiting.
    inner.generation.fetch_add(1, Ordering::Relaxed);
    activate(inner, compiled);
}

fn schedule(inner: &Arc<Inner>, compiled: CompiledBundle) {
    let generation = inner.generation.fetch_add(1, Ordering::Relaxed) + 1;
    let when = compiled.bundle().effective_at;
    let cancel = inner.cancel.clone();
    let inner = Arc::clone(inner);
    tracing::info!(
        version = compiled.version(),
        effective_at = %when,
        "scheduling config bundle"
    );
    tokio::spawn(async move {
        let wait = when
            .signed_duration_since(Utc::now())
            .to_std()
            .unwrap_or(Duration::ZERO);
        tokio::select! {
            () = cancel.cancelled() => {}
            () = tokio::time::sleep(wait) => {
                if inner.generation.load(Ordering::Relaxed) == generation {
                    activate(&inner, compiled);
                }
            }
        }
    });
}

fn activate(inner: &Inner, compiled: CompiledBundle) {
    let version = compiled.version();
    inner.current.store(Arc::new(compiled));
    record_version(version);
    tracing::info!(version, "activated config bundle");
}

fn spawn_city_watch(inner: Arc<Inner>, store: kv::Store, cancel: CancellationToken) {
    tokio::spawn(async move {
        let mut watch = match store.watch_all().await {
            Ok(watch) => watch,
            Err(err) => {
                tracing::error!(error = %err, "city lever watch failed to start");
                return;
            }
        };
        loop {
            tokio::select! {
                () = cancel.cancelled() => break,
                next = watch.next() => {
                    match next {
                        None => break,
                        Some(Err(err)) => {
                            tracing::warn!(error = %err, "city lever watch error");
                        }
                        Some(Ok(entry)) => apply_city(&inner, &entry.key, entry.operation, entry.value.as_ref()),
                    }
                }
            }
        }
    });
}

fn apply_city(inner: &Inner, key: &str, operation: kv::Operation, bytes: &[u8]) {
    let Ok(city_id) = key.parse::<i64>() else {
        return;
    };
    let mut next = inner.cities.load_full().as_ref().clone();
    if is_put(operation) {
        match serde_json::from_slice::<CityOverlay>(bytes) {
            Ok(overlay) => {
                next.insert(city_id, overlay);
            }
            Err(err) => {
                tracing::warn!(key, error = %err, "ignoring invalid city levers");
                return;
            }
        }
    } else {
        next.remove(&city_id);
    }
    inner.cities.store(Arc::new(next));
}

fn record_version(version: u64) {
    let gauge = match u32::try_from(version) {
        Ok(value) => f64::from(value),
        Err(_) => f64::from(u32::MAX),
    };
    metrics::gauge!("terra_config_version").set(gauge);
}
