//! One city-hour: claim the row, run the pipeline, commit, then publish.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use chrono::{DateTime, Datelike, Timelike, Utc};
use serde_json::{Value, json};
use terra_core::cel::CompiledBundle;
use terra_core::config_watch::CityLevers;
use terra_core::domain::{AccountId, BusinessId, GameHour};
use terra_core::reality::RealitySnapshot;
use uuid::Uuid;

use crate::ctx::{
    CityCtx, CityEvent, CityMetrics, HourOutcome, JobError, LocalTime, Notice, WeatherSample,
};
use crate::idem::notice_id;
use crate::pipeline;
use crate::store::{self, Db, PoiRow};

/// Inputs pinned for one city-hour. The worker fills these before the job starts.
pub struct JobEnv {
    /// Database.
    pub db: Arc<Db>,
    /// Config bundle pinned at the start of the job.
    pub config: Arc<CompiledBundle>,
    /// Council levers, when the city has published any.
    pub city_levers: Option<CityLevers>,
    /// Reality snapshot for the city's country.
    pub reality: Arc<RealitySnapshot>,
    /// Weather sample for this game hour.
    pub weather: WeatherSample,
    /// NATS client used for publishes and by the civic stage.
    pub nats: Option<async_nats::Client>,
    /// World bucket. Weather reads `wx/latest.json` from here.
    pub s3: Option<Arc<object_store::aws::AmazonS3>>,
    /// NPC places cached for this city.
    pub pois: Vec<PoiRow>,
}

/// Runs one city-hour.
///
/// The stage writes and the `done` mark commit together. A redelivery therefore
/// cannot apply the hour twice. Publishes happen after that commit, so a crash
/// between commit and publish drops the events for that attempt; the row is
/// already `done` and will not be run again.
///
/// # Errors
///
/// [`JobError::WaitPrevious`] and [`JobError::Busy`] ask the worker to nak.
/// [`JobError::Failed`] means the transaction was rolled back and the row is `failed`.
pub async fn run_city_hour(
    env: &JobEnv,
    city: i64,
    hour: GameHour,
) -> Result<HourOutcome, JobError> {
    let start = hour.start();
    if store::previous_blocks(&env.db, city, start)
        .await
        .map_err(JobError::Failed)?
    {
        return Err(JobError::WaitPrevious);
    }
    let token = match store::claim_run(&env.db, city, start)
        .await
        .map_err(JobError::Failed)?
    {
        store::Claim::Done => {
            metrics::counter!("terra_tick_jobs_total", "status" => "skipped").increment(1);
            return Ok(HourOutcome::Skipped);
        }
        store::Claim::Busy => return Err(JobError::Busy),
        store::Claim::Own(token) => token,
    };
    let claim_lost = Arc::new(AtomicBool::new(false));
    let beat = spawn_heartbeat(
        Arc::clone(&env.db),
        city,
        start,
        token,
        Arc::clone(&claim_lost),
    );
    let result = execute(env, city, hour, token, claim_lost).await;
    beat.abort();
    match result {
        Ok(outcome) => Ok(outcome),
        Err(err) => {
            tracing::error!(city, hour = %start, error = %err, "city hour failed");
            if let Err(mark) =
                store::mark_failed(&env.db, city, start, token, &format!("{err:#}")).await
            {
                tracing::error!(city, error = %mark, "could not mark the tick run failed");
            }
            Err(JobError::Failed(err))
        }
    }
}

/// How often the running claim is refreshed. A claim is stale after ten
/// minutes without a refresh.
const HEARTBEAT: std::time::Duration = std::time::Duration::from_secs(60);

/// Keeps `tick_runs.started_at` fresh while the city-hour runs, so a long
/// hour is not taken over by a second worker. Sets `lost` when the claim is
/// gone; the pipeline stops at the next stage boundary.
fn spawn_heartbeat(
    db: Arc<Db>,
    city: i64,
    hour: DateTime<Utc>,
    token: Uuid,
    lost: Arc<AtomicBool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(HEARTBEAT).await;
            match store::heartbeat(&db, city, hour, token).await {
                Ok(true) => {}
                Ok(false) => {
                    tracing::error!(city, hour = %hour, "tick claim lost; stopping the hour");
                    lost.store(true, Ordering::Relaxed);
                    return;
                }
                Err(err) => tracing::warn!(city, error = %err, "tick heartbeat failed"),
            }
        }
    })
}

async fn execute(
    env: &JobEnv,
    city: i64,
    hour: GameHour,
    token: Uuid,
    claim_lost: Arc<AtomicBool>,
) -> anyhow::Result<HourOutcome> {
    let started = Instant::now();
    let mut ctx = run_stages(env, city, hour, claim_lost, false).await?.0;
    // Right before the commit: the update only matches while this run still
    // owns the row, and waits for a takeover that is in flight. A run that
    // lost its claim fails here, so its writes are rolled back.
    if ctx.claim_lost.load(Ordering::Relaxed) {
        anyhow::bail!("the claim on this city-hour was lost; another worker owns it");
    }
    store::mark_done(&mut ctx.tx, city, hour.start(), token).await?;
    let mut outbox = Outbox::take(&ctx, city, hour.start());
    ctx.tx.commit().await?;
    // The wallet in `player.<id>.state` is read after the commit: the copy the
    // stages worked on can be older than a spend the api made meanwhile.
    outbox.wallets = fresh_wallets(&env.db, &outbox.wallet_accounts).await;
    let duration = started.elapsed();
    if let Some(client) = &env.nats
        && let Err(err) = publish(client, &outbox, duration).await
    {
        tracing::error!(city, error = %err, "publishing tick events");
    }
    metrics::histogram!("terra_tick_city_seconds").record(duration.as_secs_f64());
    metrics::counter!("terra_tick_jobs_total", "status" => "done").increment(1);
    Ok(HourOutcome::Done {
        metrics: outbox.metrics,
        duration,
    })
}

/// Runs the whole city-hour in a transaction that is rolled back, and returns
/// a fingerprint of everything it wrote (ledger lines by idempotency key,
/// avatars, holdings, businesses, rentals, notifications, city state). Two
/// probes of the same city-hour over the same data must match; the test
/// suite uses it to pin determinism.
///
/// # Errors
///
/// Returns the stage or database error.
pub async fn probe_city_hour(env: &JobEnv, city: i64, hour: GameHour) -> anyhow::Result<String> {
    let (mut ctx, token) =
        run_stages(env, city, hour, Arc::new(AtomicBool::new(false)), true).await?;
    let token = token.ok_or_else(|| anyhow::anyhow!("probe has no claim"))?;
    store::mark_done(&mut ctx.tx, city, hour.start(), token).await?;
    let print = terra_db::ticks::fingerprint(
        &mut ctx.tx,
        terra_core::domain::CityId::new(city),
        hour.start(),
    )
    .await?;
    ctx.tx.rollback().await?;
    Ok(print)
}

/// Loads the city, runs every stage and returns the context with its open
/// transaction. `claim_in_tx` takes the `tick_runs` row inside that
/// transaction, for [`probe_city_hour`].
async fn run_stages(
    env: &JobEnv,
    city: i64,
    hour: GameHour,
    claim_lost: Arc<AtomicBool>,
    claim_in_tx: bool,
) -> anyhow::Result<(CityCtx, Option<Uuid>)> {
    let bundle = env.config.bundle();
    let taxes = &bundle.economy.default_taxes;
    let inactivity = i16::try_from(bundle.civic.levers.inactivity_n.default).unwrap_or(i16::MAX);
    let mut tx = env.db.begin().await?;
    let mut token = None;
    if claim_in_tx
        && let terra_db::ticks::Claim::Own(own) =
            terra_db::ticks::claim_run(&mut tx, terra_core::domain::CityId::new(city), hour.start())
                .await?
    {
        token = Some(own);
    }
    store::ensure_state(
        &mut tx,
        city,
        taxes.property_rate_per_year,
        taxes.sales_rate,
        inactivity,
        bundle.housing.vacancy.base_rate,
    )
    .await?;
    let facts = store::load_city(&mut tx, city).await?;
    let local = local_time(&facts.tz, &facts.country, hour.start(), &env.config)?;
    let avatars = store::load_avatars(&mut tx, city).await?;
    let workplaces: Vec<Uuid> = avatars
        .iter()
        .filter_map(|avatar| avatar.workplace_business_id.map(BusinessId::as_uuid))
        .collect();
    let businesses = store::load_businesses(&mut tx, city, &workplaces).await?;
    let frozen = store::load_frozen(&mut tx, city).await?;
    let ids: Vec<Uuid> = avatars
        .iter()
        .map(|avatar| avatar.account_id.as_uuid())
        .collect();
    let mut wallet_accounts: Vec<AccountId> =
        avatars.iter().map(|avatar| avatar.account_id).collect();
    wallet_accounts.extend(businesses.iter().map(|business| business.owner));
    wallet_accounts.sort();
    wallet_accounts.dedup();
    let wallets = store::load_wallets(&mut tx, &wallet_accounts).await?;
    let familiarity = store::load_familiarity(&mut tx, &ids).await?;
    let stamps = store::load_stamps(&mut tx, city, &ids).await?;
    let choices = store::load_choices(&mut tx, local.date, &ids).await?;
    let friendships = store::load_friendships(&mut tx, &ids).await?;
    let plots: Vec<String> = avatars
        .iter()
        .filter_map(|avatar| avatar.home_plot_id.clone())
        .collect();
    let centroids = store::load_centroids(&mut tx, &plots).await?;
    let (listings, auctions_open, bankrupt) = store::load_counts(&mut tx, city).await?;
    let (places, competitors) = store::assemble_places(&env.pois, &businesses);
    let mut metrics = CityMetrics::empty(&facts, &env.weather);
    metrics.listings = listings;
    metrics.auctions_open = auctions_open;
    metrics.bankrupt_plots = bankrupt;
    metrics.business_count =
        i64::try_from(businesses.iter().filter(|row| !row.frozen).count()).unwrap_or(i64::MAX);
    let mut ctx = CityCtx {
        tx,
        config: Arc::clone(&env.config),
        city_levers: env.city_levers.clone(),
        hour,
        local,
        city: facts,
        reality: Arc::clone(&env.reality),
        weather: env.weather,
        avatars,
        departed: Vec::new(),
        businesses,
        places,
        npc_competitors: competitors,
        player_customers: std::collections::HashMap::new(),
        avatar_visits: std::collections::HashMap::new(),
        player_spend: std::collections::HashMap::new(),
        frozen_plots: frozen,
        wallets,
        familiarity,
        stamps,
        choices,
        friendships,
        home_centroids: centroids,
        metrics,
        ledger: crate::ledger::LedgerBatch::default(),
        diary: Vec::new(),
        notify: crate::ctx::NotifyQueue::default(),
        events: Vec::new(),
        wallet_changed: std::collections::HashSet::new(),
        charge_seq: std::collections::HashMap::new(),
        deposit_touched: Vec::new(),
        inserted_notices: Vec::new(),
        claim_lost,
        nats: env.nats.clone(),
        s3: env.s3.clone(),
    };
    pipeline::run(&mut ctx).await?;
    Ok((ctx, token))
}

fn local_time(
    tz_name: &str,
    country: &str,
    hour: DateTime<Utc>,
    config: &CompiledBundle,
) -> anyhow::Result<LocalTime> {
    let tz: chrono_tz::Tz = tz_name
        .parse()
        .map_err(|_| anyhow::anyhow!("unknown time zone {tz_name}"))?;
    let local = hour.with_timezone(&tz);
    let daily = is_first_hour_of_local_date(hour, tz);
    let hour_n = u8::try_from(local.hour()).unwrap_or(0);
    let weekday = u8::try_from(local.weekday().number_from_monday()).unwrap_or(1);
    let date = local.date_naive();
    Ok(LocalTime {
        hour: hour_n,
        weekday,
        date,
        daily,
        is_holiday: terra_core::economy::routine::is_holiday(
            country,
            date,
            &config.bundle().routine,
        ),
    })
}

/// True when `hour` is the first game hour of its local date in `tz`.
///
/// Compares the local date of the hour before. That is local hour 0 on an
/// ordinary day, the first hour after the gap when the zone skips midnight,
/// and the first of the two when midnight happens twice.
#[must_use]
pub fn is_first_hour_of_local_date(hour: DateTime<Utc>, tz: chrono_tz::Tz) -> bool {
    let Some(before) = hour.checked_sub_signed(chrono::TimeDelta::hours(1)) else {
        return true;
    };
    before.with_timezone(&tz).date_naive() != hour.with_timezone(&tz).date_naive()
}

struct Outbox {
    city: i64,
    hour: DateTime<Utc>,
    metrics: CityMetrics,
    notices: Vec<Notice>,
    events: Vec<CityEvent>,
    wallet_accounts: Vec<AccountId>,
    wallets: Vec<(Uuid, i64)>,
    inserted: Vec<crate::ctx::InsertedNotice>,
}

impl Outbox {
    fn take(ctx: &CityCtx, city: i64, hour: DateTime<Utc>) -> Self {
        let mut wallet_accounts: Vec<AccountId> = ctx.wallet_changed.iter().copied().collect();
        wallet_accounts.sort();
        Self {
            city,
            hour,
            metrics: ctx.metrics.clone(),
            notices: ctx.notify.as_slice().to_vec(),
            events: ctx.events.clone(),
            wallet_accounts,
            wallets: Vec::new(),
            inserted: ctx.inserted_notices.clone(),
        }
    }
}

async fn fresh_wallets(db: &Db, accounts: &[AccountId]) -> Vec<(Uuid, i64)> {
    if accounts.is_empty() {
        return Vec::new();
    }
    let read = async {
        let mut tx = db.begin().await?;
        let wallets = store::load_wallets(&mut tx, accounts).await?;
        tx.rollback().await?;
        anyhow::Ok(wallets)
    };
    match read.await {
        Ok(wallets) => accounts
            .iter()
            .map(|account| {
                (
                    account.as_uuid(),
                    wallets.get(account).copied().unwrap_or(0),
                )
            })
            .collect(),
        Err(err) => {
            tracing::warn!(error = %err, "could not read wallets for the state publish");
            Vec::new()
        }
    }
}

async fn publish(
    client: &async_nats::Client,
    outbox: &Outbox,
    duration: std::time::Duration,
) -> anyhow::Result<()> {
    let ts = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let hour = outbox
        .hour
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let done = json!({
        "ts": ts,
        "city_id": outbox.city,
        "hour": hour,
        "duration_ms": u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
        "metrics": outbox.metrics,
    });
    send(client, "world.tick.done".to_string(), &done).await?;
    for (index, notice) in outbox.notices.iter().enumerate() {
        let body = json!({
            "ts": ts,
            "id": notice_id(outbox.city, outbox.hour, index),
            "kind": notice.kind,
            "payload": notice.payload,
        });
        send(
            client,
            format!("player.{}.notify", notice.account.as_uuid()),
            &body,
        )
        .await?;
    }
    for notice in &outbox.inserted {
        let body = json!({
            "ts": ts,
            "id": notice.id,
            "kind": notice.kind,
            "payload": notice.payload,
        });
        send(
            client,
            format!("player.{}.notify", notice.account.as_uuid()),
            &body,
        )
        .await?;
    }
    for (account, balance) in &outbox.wallets {
        let body = json!({ "ts": ts, "wallet": { "balance": balance } });
        send(client, format!("player.{account}.state"), &body).await?;
    }
    for event in &outbox.events {
        let body = json!({
            "ts": ts,
            "kind": event.kind,
            "plot_id": event.plot_id,
            "business_id": event.business_id,
            "proposal_id": event.proposal_id,
            "data": event.data,
        });
        send(client, format!("city.{}.event", outbox.city), &body).await?;
    }
    client.flush().await?;
    Ok(())
}

async fn send(client: &async_nats::Client, subject: String, body: &Value) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec(body)?;
    client.publish(subject, bytes.into()).await?;
    Ok(())
}

/// Parses a `tick.city.*` payload.
///
/// # Errors
///
/// Returns an error when the JSON is missing `city_id` or `hour`.
pub fn parse_job(payload: &[u8]) -> anyhow::Result<(i64, GameHour)> {
    let value: Value = serde_json::from_slice(payload)?;
    let city = value
        .get("city_id")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow::anyhow!("tick job is missing city_id"))?;
    let hour_text = value
        .get("hour")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("tick job is missing hour"))?;
    let hour = DateTime::parse_from_rfc3339(hour_text)
        .map(|ts| ts.with_timezone(&Utc))
        .map_err(|_| anyhow::anyhow!("tick job hour is not a timestamp"))?;
    Ok((city, GameHour::containing(hour)))
}

/// Confirms chrono-tz can name a zone. Used by unit tests and the job.
#[must_use]
pub fn zone_known(name: &str) -> bool {
    name.parse::<chrono_tz::Tz>().is_ok()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use chrono::{NaiveDate, TimeDelta, TimeZone};

    use super::*;

    /// Counts the hours that run daily work for each local date.
    fn daily_hours_per_date(
        zone: &str,
        from: DateTime<Utc>,
        days: i64,
    ) -> BTreeMap<NaiveDate, u32> {
        let tz: chrono_tz::Tz = zone.parse().expect("zone");
        let mut counts: BTreeMap<NaiveDate, u32> = BTreeMap::new();
        for step in 0..days * 24 {
            let hour = from + TimeDelta::hours(step);
            let date = hour.with_timezone(&tz).date_naive();
            let entry = counts.entry(date).or_default();
            if is_first_hour_of_local_date(hour, tz) {
                *entry += 1;
            }
        }
        counts
    }

    fn start() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 1, 1, 12, 0, 0)
            .single()
            .expect("start")
    }

    #[test]
    fn every_local_date_runs_its_daily_work_exactly_once() {
        // Havana jumps 00:00 to 01:00 in March and repeats 00:00 to 01:00 in
        // November; Beirut jumps at 00:00 as well; Budapest never does.
        for zone in [
            "America/Havana",
            "Asia/Beirut",
            "Europe/Budapest",
            "America/Sao_Paulo",
            "UTC",
        ] {
            let counts = daily_hours_per_date(zone, start(), 400);
            // Leave out the first and last date, which the window cuts.
            let inner: Vec<_> = counts.iter().skip(1).take(counts.len() - 2).collect();
            for (date, count) in inner {
                assert_eq!(*count, 1, "{zone} {date}");
            }
        }
    }

    #[test]
    fn a_skipped_midnight_runs_daily_work_at_the_first_hour_after_the_gap() {
        // 2026-03-08: Havana goes from 23:59 to 01:00 local at 05:00 UTC.
        let tz: chrono_tz::Tz = "America/Havana".parse().expect("zone");
        let gap = Utc
            .with_ymd_and_hms(2026, 3, 8, 5, 0, 0)
            .single()
            .expect("gap");
        assert_eq!(gap.with_timezone(&tz).hour(), 1);
        assert!(
            is_first_hour_of_local_date(gap, tz),
            "01:00 is the first hour of the date"
        );
        assert!(!is_first_hour_of_local_date(gap + TimeDelta::hours(1), tz));
    }

    #[test]
    fn a_repeated_midnight_runs_daily_work_only_the_first_time() {
        // 2026-11-01: Havana goes from 01:00 back to 00:00 local at 05:00 UTC,
        // so local 00:00 happens at 04:00 UTC and again at 05:00 UTC.
        let tz: chrono_tz::Tz = "America/Havana".parse().expect("zone");
        let first = Utc
            .with_ymd_and_hms(2026, 11, 1, 4, 0, 0)
            .single()
            .expect("first");
        let second = first + TimeDelta::hours(1);
        assert_eq!(first.with_timezone(&tz).hour(), 0);
        assert_eq!(second.with_timezone(&tz).hour(), 0);
        assert!(is_first_hour_of_local_date(first, tz));
        assert!(!is_first_hour_of_local_date(second, tz));
    }
}
