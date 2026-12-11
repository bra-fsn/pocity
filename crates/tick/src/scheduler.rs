//! Leader-elected scheduler.
//!
//! After the game clock passes H+1h+30s, this enqueues `tick.city.<id>` for
//! every active city, then the missed hours of the last day, oldest first.
//! It does not enqueue while `config` / `admin.tick_paused` is the bytes `true`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde_json::json;
use terra_core::clock::GameClock;
use terra_core::domain::GameHour;
use tokio_util::sync::CancellationToken;

use crate::schedule::{self, catch_up};
use crate::store::{self, Db};

const RENEW_EVERY: Duration = Duration::from_secs(20);
const DEDUP_WINDOW: Duration = Duration::from_secs(120);
const HOUR_DONE_TIMEOUT: Duration = Duration::from_mins(50);

/// Runs until `cancel`, or returns when this process is not the leader.
///
/// # Errors
///
/// Returns an error when NATS or the database rejects the loop outright.
pub async fn run(
    db: Arc<Db>,
    nats: async_nats::Client,
    cancel: CancellationToken,
) -> anyhow::Result<()> {
    let js = async_nats::jetstream::new(nats.clone());
    let locks = js.get_key_value("locks").await?;
    let config = js.get_key_value("config").await?;
    let clock = GameClock::from_env().map_err(|err| anyhow::anyhow!("game clock: {err}"))?;
    let mut published: HashMap<(i64, DateTime<Utc>), Instant> = HashMap::new();
    let mut hours: HashMap<DateTime<Utc>, HourWait> = HashMap::new();
    let mut last_purge: Option<chrono::NaiveDate> = None;
    loop {
        if cancel.is_cancelled() {
            return Ok(());
        }
        let Ok(revision) = locks
            .create("scheduler", b"terra-tick".as_slice().into())
            .await
        else {
            tokio::select! {
                () = cancel.cancelled() => return Ok(()),
                () = tokio::time::sleep(RENEW_EVERY) => continue,
            }
        };
        tracing::info!("scheduler lock acquired");
        // The lock is renewed by its own task, so a long enqueue cannot let
        // it expire while this loop still works. When a renewal fails the
        // loop stops at its next check and another process may lead.
        let lost = Arc::new(AtomicBool::new(false));
        let renewer = {
            let locks = locks.clone();
            let lost = Arc::clone(&lost);
            let mut revision = revision;
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(RENEW_EVERY).await;
                    match locks
                        .update("scheduler", b"terra-tick".as_slice().into(), revision)
                        .await
                    {
                        Ok(next) => revision = next,
                        Err(err) => {
                            tracing::warn!(error = %err, "scheduler lock lost");
                            lost.store(true, Ordering::Relaxed);
                            return;
                        }
                    }
                }
            })
        };
        while !cancel.is_cancelled() && !lost.load(Ordering::Relaxed) {
            match config.get("admin.tick_paused").await {
                Ok(Some(value)) if value.as_ref() == b"true" => {
                    tokio::select! {
                        () = cancel.cancelled() => return Ok(()),
                        () = tokio::time::sleep(Duration::from_secs(5)) => continue,
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(error = %err, "could not read the tick pause flag");
                    tokio::select! {
                        () = cancel.cancelled() => return Ok(()),
                        () = tokio::time::sleep(Duration::from_secs(5)) => continue,
                    }
                }
            }
            if lost.load(Ordering::Relaxed) {
                break;
            }
            if let Err(err) = enqueue(&db, &js, clock, &mut published, &mut hours).await {
                tracing::error!(error = %err, "scheduler enqueue");
            }
            if lost.load(Ordering::Relaxed) {
                break;
            }
            if let Err(err) = finish_hours(&db, &nats, &mut hours).await {
                tracing::error!(error = %err, "scheduler hour_done");
            }
            if let Err(err) = refresh_gauges(&db).await {
                tracing::error!(error = %err, "scheduler gauges");
            }
            let today = Utc::now().date_naive();
            if last_purge != Some(today) {
                if let Err(err) = store::purge_old(&db, Utc::now()).await {
                    tracing::error!(error = %err, "purge_old");
                } else {
                    last_purge = Some(today);
                }
            }
            tokio::select! {
                () = cancel.cancelled() => return Ok(()),
                () = tokio::time::sleep(Duration::from_secs(5)) => {}
            }
        }
        renewer.abort();
    }
}

struct HourWait {
    cities: HashSet<i64>,
    started: Instant,
    published: bool,
}

async fn enqueue(
    db: &Db,
    js: &async_nats::jetstream::Context,
    clock: GameClock,
    published: &mut HashMap<(i64, DateTime<Utc>), Instant>,
    hours: &mut HashMap<DateTime<Utc>, HourWait>,
) -> anyhow::Result<()> {
    let latest = schedule::hour_to_process(clock.now());
    let cities = store::active_cities(db).await?;
    published.retain(|_, at| at.elapsed() < DEDUP_WINDOW);
    for (city, since) in cities {
        let earliest = GameHour::containing(since);
        let window_start = latest.start() - chrono::TimeDelta::hours(24);
        let statuses = store::run_statuses(db, city, window_start, latest.start()).await?;
        let mut skip = HashSet::new();
        for (hour, status) in &statuses {
            if status == "done" || status == "running" {
                skip.insert(GameHour::containing(*hour));
            }
        }
        for hour in catch_up(latest, earliest, &skip) {
            let key = (city, hour.start());
            if published.contains_key(&key) {
                continue;
            }
            publish_job(js, city, hour).await?;
            published.insert(key, Instant::now());
            let wait = hours.entry(hour.start()).or_insert_with(|| HourWait {
                cities: HashSet::new(),
                started: Instant::now(),
                published: false,
            });
            wait.cities.insert(city);
        }
    }
    Ok(())
}

async fn publish_job(
    js: &async_nats::jetstream::Context,
    city: i64,
    hour: GameHour,
) -> anyhow::Result<()> {
    let stamp = hour
        .start()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let body = serde_json::to_vec(&json!({
        "city_id": city,
        "hour": stamp,
        "ts": Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    }))?;
    let mut headers = async_nats::HeaderMap::new();
    headers.insert("Nats-Msg-Id", format!("{city}:{stamp}"));
    let ack = js
        .publish_with_headers(format!("tick.city.{city}"), headers, body.into())
        .await?;
    ack.await?;
    Ok(())
}

async fn finish_hours(
    db: &Db,
    nats: &async_nats::Client,
    hours: &mut HashMap<DateTime<Utc>, HourWait>,
) -> anyhow::Result<()> {
    let mut done = Vec::new();
    for (hour, wait) in hours.iter_mut() {
        if wait.published || wait.cities.is_empty() {
            continue;
        }
        let mut failed = 0_i64;
        let mut finished = 0_i64;
        for city in &wait.cities {
            let statuses = store::run_statuses(db, *city, *hour, *hour).await?;
            match statuses.get(hour).map(String::as_str) {
                Some("done") => finished += 1,
                Some("failed") => {
                    finished += 1;
                    failed += 1;
                }
                _ => {}
            }
        }
        let timed_out = wait.started.elapsed() >= HOUR_DONE_TIMEOUT;
        let cities = i64::try_from(wait.cities.len()).unwrap_or(i64::MAX);
        if finished == cities || timed_out {
            if timed_out {
                failed += cities - finished;
            }
            let body = json!({
                "ts": Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                "hour": hour.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                "cities": cities,
                "failed": failed,
            });
            let bytes = serde_json::to_vec(&body)?;
            nats.publish("world.tick.hour_done", bytes.into()).await?;
            wait.published = true;
            done.push(*hour);
            refresh_gauges(db).await?;
        }
    }
    for hour in done {
        hours.remove(&hour);
    }
    Ok(())
}

async fn refresh_gauges(db: &Db) -> anyhow::Result<()> {
    let gauges = store::gauges(db).await?;
    metrics::gauge!("terra_coin_supply_centi").set(widen(gauges.supply));
    metrics::gauge!("terra_auctions_open").set(widen(gauges.auctions_open));
    metrics::gauge!("terra_bankrupt_plots").set(widen(gauges.bankrupt_plots));
    for (housing, count) in gauges.housing {
        metrics::gauge!("terra_avatars_by_housing", "housing" => housing).set(widen(count));
    }
    Ok(())
}

fn widen(value: i64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    {
        value as f64
    }
}

/// Describes the tick gauges so the names exist before the first hour.
pub fn describe_metrics() {
    metrics::describe_gauge!("terra_coin_supply_centi", "Coin supply in centi-coins");
    metrics::describe_gauge!("terra_auctions_open", "Open auctions");
    metrics::describe_gauge!("terra_bankrupt_plots", "Bankrupt holdings");
    metrics::describe_gauge!("terra_avatars_by_housing", "Avatars by housing");
    metrics::describe_histogram!("terra_tick_city_seconds", "City-hour duration");
    metrics::describe_counter!("terra_tick_jobs_total", "City-hour attempts");
    metrics::gauge!("terra_coin_supply_centi").set(0.0);
    metrics::gauge!("terra_auctions_open").set(0.0);
    metrics::gauge!("terra_bankrupt_plots").set(0.0);
    metrics::counter!("terra_tick_jobs_total", "status" => "done").increment(0);
    metrics::counter!("terra_tick_jobs_total", "status" => "failed").increment(0);
    metrics::counter!("terra_tick_jobs_total", "status" => "skipped").increment(0);
}
