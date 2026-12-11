//! One weather sample per game hour and city.
//!
//! The weather job publishes `wx/latest.json` plus two PNG frames per valid
//! hour (`docs/explanation/weather.md`). The cache reads the manifest, picks the newest
//! step at or before the game hour (and the next step, for a blend when the
//! hour falls between steps), decodes the frames with `terra-core`, and
//! samples the city centre. Frames are kept per step. When anything is
//! missing or unreadable the sample is [`WeatherSample::clear`], with a
//! warning and `terra_tick_weather_unavailable_total`.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use object_store::ObjectStoreExt;
use object_store::aws::AmazonS3;
use object_store::path::Path;
use serde::Deserialize;
use terra_core::economy::weather::WeatherFrame;
use tokio::sync::Mutex;

use crate::ctx::WeatherSample;

/// Decoded frames kept at once (two steps for one blend, two for the next hour).
const MAX_FRAMES: usize = 4;

#[derive(Debug, Deserialize)]
struct Manifest {
    cycle: String,
    steps: Vec<String>,
}

#[derive(Default)]
struct State {
    /// Hour the manifest and samples belong to.
    hour: Option<DateTime<Utc>>,
    manifest: Option<Arc<Manifest>>,
    frames: HashMap<String, Arc<WeatherFrame>>,
    samples: HashMap<(u64, u64), WeatherSample>,
}

/// Weather frames and per-hour samples.
pub struct WeatherCache {
    state: Mutex<State>,
    /// Key prefix of the weather job's output, `wx` in production.
    prefix: String,
}

impl Default for WeatherCache {
    fn default() -> Self {
        Self::new()
    }
}

impl WeatherCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::with_prefix("wx")
    }

    /// A cache that reads `<prefix>/latest.json`. Tests use a scratch prefix.
    #[must_use]
    pub fn with_prefix(prefix: &str) -> Self {
        Self {
            state: Mutex::new(State::default()),
            prefix: prefix.trim_matches('/').to_owned(),
        }
    }

    /// Weather at `lon`, `lat` for `hour`.
    ///
    /// The manifest is read once per game hour and each frame once. Any
    /// failure degrades to [`WeatherSample::clear`] for that hour.
    pub async fn get(
        &self,
        hour: DateTime<Utc>,
        lon: f64,
        lat: f64,
        store: Option<&AmazonS3>,
    ) -> WeatherSample {
        let mut state = self.state.lock().await;
        if state.hour != Some(hour) {
            state.hour = Some(hour);
            state.samples.clear();
            state.manifest = if let Some(store) = store {
                read_manifest(store, &self.prefix).await
            } else {
                unavailable("weather bucket is not configured");
                None
            };
        }
        let key = (lon.to_bits(), lat.to_bits());
        if let Some(sample) = state.samples.get(&key) {
            return *sample;
        }
        let sample = match (store, state.manifest.clone()) {
            (Some(store), Some(manifest)) => {
                sample_at(&mut state, store, &self.prefix, &manifest, hour, lon, lat)
                    .await
                    .unwrap_or(WeatherSample::clear())
            }
            _ => WeatherSample::clear(),
        };
        state.samples.insert(key, sample);
        sample
    }
}

fn unavailable(reason: &str) {
    tracing::warn!(reason, "weather unavailable, using a clear sample");
    metrics::counter!("terra_tick_weather_unavailable_total").increment(1);
}

async fn read_manifest(store: &AmazonS3, prefix: &str) -> Option<Arc<Manifest>> {
    let key = format!("{prefix}/latest.json");
    let bytes = match fetch(store, &key).await {
        Ok(bytes) => bytes,
        Err(err) => {
            unavailable(&format!("{key}: {err}"));
            return None;
        }
    };
    match serde_json::from_slice::<Manifest>(&bytes) {
        Ok(manifest) if !manifest.steps.is_empty() => Some(Arc::new(manifest)),
        Ok(_) => {
            unavailable("the weather manifest has no steps");
            None
        }
        Err(err) => {
            unavailable(&format!("{key} is not valid: {err}"));
            None
        }
    }
}

async fn fetch(store: &AmazonS3, key: &str) -> Result<Vec<u8>, object_store::Error> {
    let got = store.get(&Path::from(key)).await?;
    Ok(got.bytes().await?.to_vec())
}

/// Parses a step name such as `2026-12-10T06Z`.
fn step_time(step: &str) -> Option<DateTime<Utc>> {
    let text = format!("{}:00", step.trim_end_matches('Z'));
    let naive = NaiveDateTime::parse_from_str(&text, "%Y-%m-%dT%H:%M").ok()?;
    Some(Utc.from_utc_datetime(&naive))
}

/// Indices of the newest step at or before `hour` and the step after it.
///
/// Before the first step the first is used alone; past the last step the
/// last is. Steps that do not parse are skipped.
fn bracket(
    steps: &[(usize, DateTime<Utc>)],
    hour: DateTime<Utc>,
) -> Option<(usize, Option<usize>)> {
    let first = steps.first()?;
    let mut at = 0;
    for (pos, (_, time)) in steps.iter().enumerate() {
        if *time <= hour {
            at = pos;
        }
    }
    let (index, time) = steps.get(at).copied().unwrap_or(*first);
    if time >= hour {
        return Some((index, None));
    }
    Some((index, steps.get(at + 1).map(|(next, _)| *next)))
}

async fn sample_at(
    state: &mut State,
    store: &AmazonS3,
    prefix: &str,
    manifest: &Manifest,
    hour: DateTime<Utc>,
    lon: f64,
    lat: f64,
) -> Option<WeatherSample> {
    let mut parsed: Vec<(usize, DateTime<Utc>)> = manifest
        .steps
        .iter()
        .enumerate()
        .filter_map(|(index, step)| step_time(step).map(|time| (index, time)))
        .collect();
    parsed.sort_by_key(|(_, time)| *time);
    let (now_index, next_index) = bracket(&parsed, hour)?;
    let now_frame = frame(state, store, prefix, manifest, now_index).await?;
    let now_sample = now_frame.sample(lon, lat);
    let Some(next_index) = next_index else {
        return Some(now_sample);
    };
    let next_frame = frame(state, store, prefix, manifest, next_index).await?;
    let from = step_time(manifest.steps.get(now_index)?)?;
    let to = step_time(manifest.steps.get(next_index)?)?;
    let span = (to - from).num_seconds();
    if span <= 0 {
        return Some(now_sample);
    }
    #[allow(clippy::cast_precision_loss)]
    let t = (hour - from).num_seconds() as f64 / span as f64;
    Some(WeatherFrame::lerp(
        &now_sample,
        &next_frame.sample(lon, lat),
        t,
    ))
}

async fn frame(
    state: &mut State,
    store: &AmazonS3,
    prefix: &str,
    manifest: &Manifest,
    index: usize,
) -> Option<Arc<WeatherFrame>> {
    let step = manifest.steps.get(index)?;
    let key = format!("{}/{step}", manifest.cycle);
    if let Some(found) = state.frames.get(&key) {
        return Some(Arc::clone(found));
    }
    let path_a = format!("{prefix}/{key}/a.png");
    let path_b = format!("{prefix}/{key}/b.png");
    let (a, b) = match tokio::try_join!(fetch(store, &path_a), fetch(store, &path_b)) {
        Ok(pair) => pair,
        Err(err) => {
            unavailable(&format!("{prefix}/{key}: {err}"));
            return None;
        }
    };
    let decoded = tokio::task::spawn_blocking(move || WeatherFrame::decode(&a, &b)).await;
    let decoded = match decoded {
        Ok(Ok(frame)) => Arc::new(frame),
        Ok(Err(err)) => {
            unavailable(&format!("{prefix}/{key} does not decode: {err}"));
            return None;
        }
        Err(err) => {
            unavailable(&format!("{prefix}/{key} decode task failed: {err}"));
            return None;
        }
    };
    if state.frames.len() >= MAX_FRAMES {
        state.frames.clear();
    }
    state.frames.insert(key, Arc::clone(&decoded));
    Some(decoded)
}

/// Builds the world bucket from `S3_*` when the endpoint and bucket are set.
pub fn world_bucket() -> Option<Arc<AmazonS3>> {
    let endpoint = std::env::var("S3_ENDPOINT").ok()?;
    let bucket = std::env::var("S3_BUCKET_WORLD").ok()?;
    let region = std::env::var("S3_REGION").unwrap_or_else(|_| String::from("eu-central-1"));
    let key = std::env::var("S3_ACCESS_KEY_ID").unwrap_or_default();
    let secret = std::env::var("S3_SECRET_ACCESS_KEY").unwrap_or_default();
    let path_style =
        std::env::var("S3_FORCE_PATH_STYLE").is_ok_and(|value| value == "true" || value == "1");
    let allow_http = endpoint.starts_with("http://");
    match object_store::aws::AmazonS3Builder::new()
        .with_bucket_name(bucket)
        .with_region(region)
        .with_access_key_id(key)
        .with_secret_access_key(secret)
        .with_endpoint(endpoint)
        .with_allow_http(allow_http)
        .with_virtual_hosted_style_request(!path_style)
        .build()
    {
        Ok(store) => Some(Arc::new(store)),
        Err(err) => {
            tracing::warn!(error = %err, "weather bucket is not usable");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_parse_and_bracket_the_hour() {
        let at = |h| {
            Utc.with_ymd_and_hms(2026, 12, 10, h, 0, 0)
                .single()
                .expect("time")
        };
        assert_eq!(step_time("2026-12-10T06Z"), Some(at(6)));
        assert_eq!(step_time("nonsense"), None);
        let steps = vec![(0, at(6)), (1, at(7)), (2, at(8))];
        assert_eq!(bracket(&steps, at(7)), Some((1, None)));
        assert_eq!(bracket(&steps, at(5)), Some((0, None)));
        assert_eq!(bracket(&steps, at(23)), Some((2, None)));
        let half = at(6) + chrono::TimeDelta::minutes(30);
        assert_eq!(bracket(&steps, half), Some((0, Some(1))));
    }
}
