//! Pull consumer for `tick.city.*`.
//!
//! A job whose previous hour is unfinished, or whose row is still owned by
//! another worker, is acked and published again after 30 seconds, so waiting
//! does not use up its delivery budget. A job that fails is naked with a
//! growing delay and terminated after five deliveries.

use std::sync::Arc;
use std::time::Duration;

use async_nats::jetstream::AckKind;
use futures::StreamExt;
use terra_core::clock::GameClock;
use terra_core::config_watch::ConfigHandle;
use tokio::sync::{Mutex, Semaphore};
use tokio_util::sync::CancellationToken;

use crate::ctx::JobError;
use crate::job::{self, JobEnv};
use crate::reality::RealityCache;
use crate::store::{self, Db, PoiRow};
use crate::weather::WeatherCache;

const PROGRESS_EVERY: Duration = Duration::from_secs(60);
const NAK_BASE: Duration = Duration::from_secs(30);
const POI_TTL: Duration = Duration::from_hours(6);

struct PoiEntry {
    at: std::time::Instant,
    pois: Vec<PoiRow>,
}

/// Runs the pull consumer until `cancel`.
///
/// # Errors
///
/// Returns an error when the stream or the consumer cannot be opened.
pub async fn run(
    db: Arc<Db>,
    nats: async_nats::Client,
    config: Arc<ConfigHandle>,
    cancel: CancellationToken,
) -> anyhow::Result<()> {
    let concurrency = worker_concurrency();
    let js = async_nats::jetstream::new(nats.clone());
    let stream = js.get_stream("TICK").await?;
    let consumer: async_nats::jetstream::consumer::PullConsumer = stream
        .get_consumer("tick-workers")
        .await
        .map_err(anyhow::Error::from_boxed)?;
    let mut messages = consumer.messages().await?;
    let limit = Arc::new(Semaphore::new(concurrency));
    let clock = GameClock::from_env().map_err(|err| anyhow::anyhow!("game clock: {err}"))?;
    tracing::info!(game_now = %clock.now(), "tick worker ready");
    let weather = Arc::new(WeatherCache::new());
    let reality = Arc::new(RealityCache::new());
    let pois = Arc::new(Mutex::new(std::collections::HashMap::<i64, PoiEntry>::new()));
    let bucket = crate::weather::world_bucket();
    watch_reality(nats.clone(), Arc::clone(&reality));
    while let Some(next) = messages.next().await {
        if cancel.is_cancelled() {
            break;
        }
        let message = match next {
            Ok(message) => message,
            Err(err) => {
                tracing::error!(error = %err, "tick consumer");
                continue;
            }
        };
        let Ok(permit) = limit.clone().acquire_owned().await else {
            break;
        };
        let db = Arc::clone(&db);
        let config = Arc::clone(&config);
        let weather = Arc::clone(&weather);
        let reality = Arc::clone(&reality);
        let pois = Arc::clone(&pois);
        let bucket = bucket.clone();
        let client = nats.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(err) =
                handle(message, db, config, client, weather, reality, pois, bucket).await
            {
                tracing::error!(error = %err, "tick message");
            }
        });
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn handle(
    message: async_nats::jetstream::Message,
    db: Arc<Db>,
    config: Arc<ConfigHandle>,
    nats: async_nats::Client,
    weather: Arc<WeatherCache>,
    reality: Arc<RealityCache>,
    pois: Arc<Mutex<std::collections::HashMap<i64, PoiEntry>>>,
    bucket: Option<Arc<object_store::aws::AmazonS3>>,
) -> anyhow::Result<()> {
    let delivered = message.info().map_or(1, |info| info.delivered);
    let parsed = match job::parse_job(&message.payload) {
        Ok(job) => job,
        Err(err) => {
            tracing::error!(error = %err, "discarding tick job");
            message
                .ack_with(AckKind::Term)
                .await
                .map_err(anyhow::Error::from_boxed)?;
            metrics::counter!("terra_tick_jobs_total", "status" => "failed").increment(1);
            return Ok(());
        }
    };
    let (city, hour) = parsed;
    let nats_for_wait = nats.clone();
    if delivered > 5 {
        tracing::error!(
            city,
            deliveries = delivered,
            "tick job exceeded max deliveries"
        );
        message
            .ack_with(AckKind::Term)
            .await
            .map_err(anyhow::Error::from_boxed)?;
        metrics::counter!("terra_tick_jobs_total", "status" => "failed").increment(1);
        return Ok(());
    }
    let bundle = config.current();
    let levers = config.city_levers(terra_core::domain::CityId::new(city));
    let (country, lon, lat) = centre_of(&db, city).await;
    let sample = weather.get(hour.start(), lon, lat, bucket.as_deref()).await;
    let snap = reality.get(&db, &country).await;
    let cached = load_pois(&db, &pois, city).await?;
    let env = JobEnv {
        db,
        config: bundle,
        city_levers: levers,
        reality: snap,
        weather: sample,
        nats: Some(nats),
        s3: bucket,
        pois: cached,
    };
    let work = job::run_city_hour(&env, city, hour);
    tokio::pin!(work);
    let result = loop {
        tokio::select! {
            result = &mut work => break result,
            () = tokio::time::sleep(PROGRESS_EVERY) => {
                if let Err(err) = message.ack_with(AckKind::Progress).await {
                    tracing::warn!(error = %err, "progress ack");
                }
            }
        }
    };
    match result {
        Ok(_) => message.ack().await.map_err(anyhow::Error::from_boxed)?,
        Err(JobError::WaitPrevious | JobError::Busy) => {
            // Waiting is not a failure. A nak counts as a delivery, and five
            // of them would terminate the job during a catch-up, so the
            // message is acked and a fresh copy is published after the delay.
            message.ack().await.map_err(anyhow::Error::from_boxed)?;
            republish_later(nats_for_wait, city, hour, NAK_BASE);
        }
        Err(JobError::Failed(_)) if delivered >= 5 => {
            tracing::error!(city, deliveries = delivered, "terminating tick job");
            message
                .ack_with(AckKind::Term)
                .await
                .map_err(anyhow::Error::from_boxed)?;
            metrics::counter!("terra_tick_jobs_total", "status" => "failed").increment(1);
        }
        Err(JobError::Failed(_)) => {
            let shift = u32::try_from(delivered.saturating_sub(1))
                .unwrap_or(4)
                .min(4);
            let delay = NAK_BASE.saturating_mul(1_u32 << shift);
            message
                .ack_with(AckKind::Nak(Some(delay)))
                .await
                .map_err(anyhow::Error::from_boxed)?;
        }
    }
    Ok(())
}

/// Publishes the same job again after `delay`, as a new message with its own
/// delivery count.
fn republish_later(
    nats: async_nats::Client,
    city: i64,
    hour: terra_core::domain::GameHour,
    delay: Duration,
) {
    tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        let stamp = hour
            .start()
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let body = serde_json::json!({
            "city_id": city,
            "hour": stamp,
            "ts": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        });
        let Ok(bytes) = serde_json::to_vec(&body) else {
            return;
        };
        let js = async_nats::jetstream::new(nats);
        let mut headers = async_nats::HeaderMap::new();
        headers.insert(
            "Nats-Msg-Id",
            format!("{city}:{stamp}:wait:{}", chrono::Utc::now().timestamp()),
        );
        match js
            .publish_with_headers(format!("tick.city.{city}"), headers, bytes.into())
            .await
        {
            Ok(ack) => {
                if let Err(err) = ack.await {
                    tracing::warn!(city, error = %err, "republishing a waiting tick job");
                }
            }
            Err(err) => tracing::warn!(city, error = %err, "republishing a waiting tick job"),
        }
    });
}

fn watch_reality(nats: async_nats::Client, cache: Arc<RealityCache>) {
    tokio::spawn(async move {
        let Ok(mut sub) = nats.subscribe("world.reality.updated").await else {
            tracing::warn!("could not subscribe to reality updates");
            return;
        };
        while sub.next().await.is_some() {
            cache.invalidate().await;
        }
    });
}

async fn centre_of(db: &Db, city: i64) -> (String, f64, f64) {
    let fallback = (String::from("HU"), 19.04, 47.5);
    let Ok(mut tx) = db.begin().await else {
        return fallback;
    };
    let found = store::load_city(&mut tx, city).await;
    let _ = tx.rollback().await;
    match found {
        Ok(city) => (city.country, city.lon, city.lat),
        Err(_) => fallback,
    }
}

async fn load_pois(
    db: &Db,
    cache: &Mutex<std::collections::HashMap<i64, PoiEntry>>,
    city: i64,
) -> anyhow::Result<Vec<PoiRow>> {
    {
        let guard = cache.lock().await;
        if let Some(entry) = guard.get(&city)
            && entry.at.elapsed() < POI_TTL
        {
            return Ok(entry.pois.clone());
        }
    }
    let mut tx = db.begin().await?;
    let pois = store::load_pois(&mut tx, city).await?;
    tx.rollback().await?;
    cache.lock().await.insert(
        city,
        PoiEntry {
            at: std::time::Instant::now(),
            pois: pois.clone(),
        },
    );
    Ok(pois)
}

fn worker_concurrency() -> usize {
    std::env::var("TICK_WORKER_CONCURRENCY")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|value: &usize| *value > 0)
        .unwrap_or(4)
}
