//! The tick's door to `terra-db`.
//!
//! This module holds no SQL. It opens the city-hour transaction, converts
//! between the tick's row types and the `terra-db` ones, and gives the stages
//! the functions they call. Ledger movement goes through
//! [`terra_db::ledger::post_ex`] (`game.post_tx_ex`).

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use terra_core::domain::{
    AccountId, BusinessCategory, CityId, Coins, GameHour, LedgerAccount, LedgerKind, PriceLevel,
};
use terra_db::DbError;
use terra_db::ticks::{self, TickAvatar};
use uuid::Uuid;

pub use terra_db::ticks::{Claim, Gauges};

/// How long a tick statement waits for a row lock before it fails with a
/// conflict (the item is skipped or the hour retried, see `CityCtx::charge`).
pub const LOCK_TIMEOUT_MS: u32 = 5_000;

use crate::ctx::{
    AvatarRow, BusinessRow, CityFacts, Competitor, FriendState, Place, Tx, VisitState,
};

/// Connection pool.
#[derive(Clone)]
pub struct Db {
    pool: PgPool,
}

impl Db {
    /// Connects.
    ///
    /// # Errors
    ///
    /// Returns an error when the database rejects the connection.
    pub async fn connect(url: &str, max_connections: u32) -> anyhow::Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(max_connections)
            .connect(url)
            .await?;
        Ok(Self { pool })
    }

    /// The underlying pool.
    #[must_use]
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Opens a transaction with a lock timeout of [`LOCK_TIMEOUT_MS`], so a
    /// wait behind the api (or a deadlock) fails the statement instead of
    /// hanging the hour. Commit it with [`terra_db::Tx::commit`].
    ///
    /// # Errors
    ///
    /// Returns an error when `BEGIN` fails.
    pub async fn begin(&self) -> anyhow::Result<Tx> {
        let mut tx = terra_db::Tx::from_transaction(self.pool.begin().await?);
        tx.set_lock_timeout(LOCK_TIMEOUT_MS).await?;
        Ok(tx)
    }

    /// True when the game tables the tick needs are present.
    ///
    /// # Errors
    ///
    /// Returns an error when the probe query fails.
    pub async fn schema_ready(&self) -> anyhow::Result<bool> {
        let mut tx = self.begin().await?;
        let ready = ticks::schema_ready(&mut tx).await?;
        tx.rollback().await?;
        Ok(ready)
    }
}

fn city_id(city: i64) -> CityId {
    CityId::new(city)
}

/// Inserts or takes over `tick_runs` for this city-hour.
///
/// # Errors
///
/// Returns an error when the row cannot be locked.
pub async fn claim_run(db: &Db, city: i64, hour: DateTime<Utc>) -> anyhow::Result<Claim> {
    let mut tx = db.begin().await?;
    let claim = ticks::claim_run(&mut tx, city_id(city), hour).await?;
    tx.commit().await?;
    Ok(claim)
}

/// Refreshes the claim so another worker does not take the hour over.
/// Returns false when the claim is gone.
///
/// # Errors
///
/// Returns an error when the update fails.
pub async fn heartbeat(
    db: &Db,
    city: i64,
    hour: DateTime<Utc>,
    token: Uuid,
) -> anyhow::Result<bool> {
    let mut tx = db.begin().await?;
    let alive = ticks::heartbeat(&mut tx, city_id(city), hour, token).await?;
    tx.commit().await?;
    Ok(alive)
}

/// True when a previous hour exists and is not `done`.
///
/// # Errors
///
/// Returns an error when the lookup fails.
pub async fn previous_blocks(db: &Db, city: i64, hour: DateTime<Utc>) -> anyhow::Result<bool> {
    let mut tx = db.begin().await?;
    let blocked = ticks::previous_blocks(&mut tx, city_id(city), hour).await?;
    tx.rollback().await?;
    Ok(blocked)
}

/// Marks the run `done` inside the city-hour transaction. Fails when the
/// claim is no longer this run's, so the caller does not commit.
///
/// # Errors
///
/// Returns an error when the row is missing or belongs to another run.
pub async fn mark_done(
    tx: &mut Tx,
    city: i64,
    hour: DateTime<Utc>,
    token: Uuid,
) -> anyhow::Result<()> {
    ticks::mark_done(tx, city_id(city), hour, token)
        .await
        .map_err(|err| anyhow::anyhow!("tick claim lost or missing for city {city}: {err}"))
}

/// Marks the run `failed` after the work transaction has rolled back.
///
/// # Errors
///
/// Returns an error when the update fails.
pub async fn mark_failed(
    db: &Db,
    city: i64,
    hour: DateTime<Utc>,
    token: Uuid,
    error: &str,
) -> anyhow::Result<()> {
    let mut tx = db.begin().await?;
    ticks::mark_failed(&mut tx, city_id(city), hour, token, error).await?;
    tx.commit().await?;
    Ok(())
}

/// Creates `city_state` from config defaults when the city has none.
///
/// # Errors
///
/// Returns an error when the insert fails.
pub async fn ensure_state(
    tx: &mut Tx,
    city: i64,
    property_tax: f64,
    sales_tax: f64,
    inactivity_n: i16,
    vacancy: f64,
) -> anyhow::Result<()> {
    ticks::ensure_city_state(
        tx,
        city_id(city),
        property_tax,
        sales_tax,
        inactivity_n,
        vacancy,
    )
    .await?;
    Ok(())
}

/// Loads registry facts and `city_state`.
///
/// # Errors
///
/// Returns an error when the city is missing from the registry or has no state row.
pub async fn load_city(tx: &mut Tx, city: i64) -> anyhow::Result<CityFacts> {
    let row = match ticks::load_city(tx, city_id(city)).await {
        Ok(row) => row,
        Err(DbError::NotFound) => {
            anyhow::bail!("city {city} is not in the registry")
        }
        Err(err) => return Err(err.into()),
    };
    Ok(CityFacts {
        id: city_id(city),
        name: row.name,
        country: row.country,
        tz: row.tz,
        lon: row.lon,
        lat: row.lat,
        population: row.population,
        area_km2: row.area_km2,
        members: row.members,
        price_index: row.price_index,
        wage_index: row.wage_index,
        vacancy_rate: row.vacancy_rate,
        property_tax_rate: row.property_tax_rate,
        sales_tax_rate: row.sales_tax_rate,
        city_id: city_id(city),
        budget: row.budget,
        budget_effects: row.budget_effects,
    })
}

/// Writes the compounded indexes.
///
/// # Errors
///
/// Returns an error when the update fails.
pub async fn set_indices(tx: &mut Tx, city: i64, price: f64, wage: f64) -> anyhow::Result<()> {
    ticks::set_indices(tx, city_id(city), price, wage).await?;
    Ok(())
}

/// Avatars whose current city is `city`, ordered by account id.
///
/// # Errors
///
/// Returns an error when a row cannot be decoded.
pub async fn load_avatars(tx: &mut Tx, city: i64) -> anyhow::Result<Vec<AvatarRow>> {
    Ok(ticks::load_avatars(tx, city_id(city))
        .await?
        .into_iter()
        .map(avatar_row)
        .collect())
}

fn avatar_row(row: TickAvatar) -> AvatarRow {
    let mut avatar = AvatarRow {
        account_id: row.account_id,
        suspended: row.suspended,
        city_id: row.city_id,
        lon: row.lon,
        lat: row.lat,
        home_plot_id: row.home_plot_id,
        housing: row.housing,
        profession: row.profession,
        seniority: row.seniority,
        hours_worked: row.hours_worked,
        training: row.training,
        workplace_poi_id: row.workplace_poi_id,
        workplace_business_id: row.workplace_business_id,
        wage_override: row.wage_override,
        needs: row.needs,
        traits: row.traits,
        hobbies: row.hobbies,
        daily_budget: row.daily_budget,
        travel: row.travel,
        activity_kind: row.activity_kind,
        activity_place: row.activity_place,
        activity_lon: row.activity_lon,
        activity_lat: row.activity_lat,
        activity_until: row.activity_until,
        spent_day: row.spent_day,
        spent_today: row.spent_today,
        nudges_today: row.nudges_today,
        in_transit: false,
        just_graduated: false,
        dirty: false,
        base: None,
    };
    avatar.base = Some(std::sync::Arc::new(avatar.clone()));
    avatar
}

/// Open businesses in the city, plus any ids the caller still needs.
///
/// # Errors
///
/// Returns an error when the query fails.
pub async fn load_businesses(
    tx: &mut Tx,
    city: i64,
    extra: &[Uuid],
) -> anyhow::Result<Vec<BusinessRow>> {
    let rows = ticks::load_open_businesses(tx, city_id(city), extra).await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(BusinessRow {
            business_id: row.business_id,
            plot_id: row.plot_id,
            owner: row.owner,
            category: row
                .category
                .parse()
                .map_err(|_| anyhow::anyhow!("unknown category {}", row.category))?,
            price_level: row
                .price_level
                .parse()
                .map_err(|_| anyhow::anyhow!("unknown price level {}", row.price_level))?,
            hours: row
                .hours
                .parse()
                .map_err(|_| anyhow::anyhow!("unknown hours {}", row.hours))?,
            staff: i32::from(row.staff),
            quality: f64::from(row.quality),
            origin_poi_id: row.origin_poi_id,
            lon: row.lon,
            lat: row.lat,
            frozen: row.frozen,
        });
    }
    Ok(out)
}

/// A registry POI the routine can visit.
#[derive(Debug, Clone)]
pub struct PoiRow {
    /// POI id.
    pub poi_id: String,
    /// Business category text, when set.
    pub category: Option<String>,
    /// Civic kind text, when set.
    pub civic_kind: Option<String>,
    /// OSM key.
    pub osm_key: String,
    /// OSM value.
    pub osm_value: String,
    /// Longitude.
    pub lon: f64,
    /// Latitude.
    pub lat: f64,
}

/// POIs inside the city polygon. An empty list when the registry table is absent.
///
/// # Errors
///
/// Returns an error when the query fails.
pub async fn load_pois(tx: &mut Tx, city: i64) -> anyhow::Result<Vec<PoiRow>> {
    let rows = ticks::load_pois(tx, city_id(city)).await?;
    if rows.is_empty() {
        tracing::warn!(
            city,
            "no registry POIs; visits fall back to player businesses"
        );
    }
    Ok(rows
        .into_iter()
        .map(|poi| PoiRow {
            poi_id: poi.poi_id,
            category: poi.category,
            civic_kind: poi.civic_kind,
            osm_key: poi.osm_key,
            osm_value: poi.osm_value,
            lon: poi.lon,
            lat: poi.lat,
        })
        .collect())
}

/// Plot ids with `frozen = true` in this city.
///
/// # Errors
///
/// Returns an error when the query fails.
pub async fn load_frozen(tx: &mut Tx, city: i64) -> anyhow::Result<HashSet<String>> {
    Ok(ticks::frozen_plots(tx, city_id(city)).await?)
}

/// Player wallet balances for the accounts.
///
/// # Errors
///
/// Returns an error when the query fails.
pub async fn load_wallets(
    tx: &mut Tx,
    accounts: &[AccountId],
) -> anyhow::Result<HashMap<AccountId, i64>> {
    let ledger: Vec<LedgerAccount> = accounts
        .iter()
        .map(|id| LedgerAccount::Player(*id))
        .collect();
    let balances = terra_db::ledger::balances(tx, &ledger).await?;
    Ok(accounts
        .iter()
        .copied()
        .zip(balances.into_iter().map(Coins::centi))
        .collect())
}

/// Familiarity rows for these accounts.
///
/// # Errors
///
/// Returns an error when the query fails.
pub async fn load_familiarity(
    tx: &mut Tx,
    accounts: &[Uuid],
) -> anyhow::Result<HashMap<AccountId, HashMap<String, VisitState>>> {
    let mut out: HashMap<AccountId, HashMap<String, VisitState>> = HashMap::new();
    for (account, place, visits, level) in ticks::load_familiarity(tx, accounts).await? {
        out.entry(account)
            .or_default()
            .insert(place, VisitState { visits, level });
    }
    Ok(out)
}

/// Stamps these accounts already hold in the city.
///
/// # Errors
///
/// Returns an error when the query fails.
pub async fn load_stamps(
    tx: &mut Tx,
    city: i64,
    accounts: &[Uuid],
) -> anyhow::Result<HashMap<AccountId, HashSet<String>>> {
    let mut out: HashMap<AccountId, HashSet<String>> = HashMap::new();
    for (account, stamp) in ticks::load_stamps(tx, city_id(city), accounts).await? {
        out.entry(account).or_default().insert(stamp);
    }
    Ok(out)
}

/// Chosen daily options for the local date.
///
/// # Errors
///
/// Returns an error when the query fails.
pub async fn load_choices(
    tx: &mut Tx,
    day: NaiveDate,
    accounts: &[Uuid],
) -> anyhow::Result<HashMap<(AccountId, String), String>> {
    Ok(ticks::load_choices(tx, day, accounts)
        .await?
        .into_iter()
        .map(|(account, slot, chosen)| ((account, slot), chosen))
        .collect())
}

/// Friendships that touch any of these accounts.
///
/// # Errors
///
/// Returns an error when the query fails.
pub async fn load_friendships(
    tx: &mut Tx,
    accounts: &[Uuid],
) -> anyhow::Result<HashMap<(AccountId, AccountId), FriendState>> {
    Ok(ticks::load_friendships(tx, accounts)
        .await?
        .into_iter()
        .map(|(a, b, meets, level)| ((a, b), FriendState { meets, level }))
        .collect())
}

/// Centroids for home plots.
///
/// # Errors
///
/// Returns an error when the query fails.
pub async fn load_centroids(
    tx: &mut Tx,
    plots: &[String],
) -> anyhow::Result<HashMap<String, (f64, f64)>> {
    Ok(ticks::load_centroids(tx, plots).await?)
}

/// Counts used by the metrics object.
///
/// # Errors
///
/// Returns an error when a count fails.
pub async fn load_counts(tx: &mut Tx, city: i64) -> anyhow::Result<(i64, i64, i64)> {
    Ok(ticks::load_counts(tx, city_id(city)).await?)
}

/// City centre, or `None` when the registry has no such city.
///
/// # Errors
///
/// Returns an error when the query fails.
pub async fn city_centre(tx: &mut Tx, city: i64) -> anyhow::Result<Option<(f64, f64)>> {
    Ok(ticks::city_centre(tx, city_id(city)).await?)
}

/// Writes what the tick changed on one avatar since it loaded the row.
///
/// Only the changed columns are written, as deltas or compare-and-set (see
/// [`terra_db::ticks`]), so an api change made during the hour survives.
/// Skipped groups are logged and counted. Returns `false` when the position
/// group was skipped: the row moved (the api completed the trip, or redirected
/// it) after the tick loaded it, so whatever the tick announced about that
/// move must not be written.
///
/// # Errors
///
/// Returns an error when an update fails.
pub async fn write_avatar(tx: &mut Tx, avatar: &AvatarRow) -> anyhow::Result<bool> {
    let Some(base) = avatar.base.as_deref() else {
        return Ok(true);
    };
    let changes = avatar_changes(base, avatar);
    let skipped = ticks::write_avatar_changes(tx, avatar.account_id, &changes).await?;
    let position_applied = !skipped.contains(&"position");
    for group in skipped {
        metrics::counter!("terra_tick_write_skipped_total", "row" => "avatar", "group" => group)
            .increment(1);
        tracing::warn!(account = %avatar.account_id, group, "avatar changed during the hour; tick write skipped");
    }
    Ok(position_applied)
}

/// The difference between the avatar as loaded and now.
#[must_use]
pub fn avatar_changes(base: &AvatarRow, now: &AvatarRow) -> ticks::AvatarChanges {
    let mut changes = ticks::AvatarChanges::default();
    let activity_now = now.activity_kind.map(|kind| {
        (
            kind,
            now.activity_place.clone(),
            now.activity_lon,
            now.activity_lat,
            now.activity_until,
        )
    });
    let activity_base = base.activity_kind.map(|kind| {
        (
            kind,
            base.activity_place.clone(),
            base.activity_lon,
            base.activity_lat,
            base.activity_until,
        )
    });
    let moved = base.city_id != now.city_id
        || base.lon.to_bits() != now.lon.to_bits()
        || base.lat.to_bits() != now.lat.to_bits()
        || base.travel != now.travel
        || activity_base != activity_now;
    if moved {
        changes.position = Some(ticks::PositionChange {
            travel_before: base.travel.clone(),
            city_id: now.city_id,
            lon: now.lon,
            lat: now.lat,
            travel: now.travel.clone(),
            activity: activity_now.and_then(|(kind, place, lon, lat, until)| {
                until.map(|until| (kind, place, lon, lat, until))
            }),
        });
    }
    let needs = (
        now.needs.food - base.needs.food,
        now.needs.rest - base.needs.rest,
        now.needs.fun - base.needs.fun,
    );
    if needs != (0.0, 0.0, 0.0) {
        changes.needs_delta = Some(needs);
    }
    if base.housing != now.housing || base.home_plot_id != now.home_plot_id {
        changes.home = Some(ticks::HomeChange {
            housing_before: base.housing,
            home_before: base.home_plot_id.clone(),
            housing: now.housing,
            home: now.home_plot_id.clone(),
        });
    }
    let hours_reset = now.hours_worked < base.hours_worked;
    let job_changed = base.profession != now.profession
        || base.seniority != now.seniority
        || base.training != now.training
        || base.workplace_poi_id != now.workplace_poi_id
        || base.workplace_business_id != now.workplace_business_id
        || base.wage_override != now.wage_override
        || hours_reset;
    if job_changed {
        changes.job = Some(ticks::JobChange {
            training_before: base.training.clone(),
            workplace_business_before: base.workplace_business_id,
            workplace_poi_before: base.workplace_poi_id.clone(),
            profession: now.profession.clone(),
            seniority: now.seniority,
            reset_hours: hours_reset.then_some(now.hours_worked),
            training: now.training.clone(),
            workplace_poi_id: now.workplace_poi_id.clone(),
            workplace_business_id: now.workplace_business_id,
            wage_override: now.wage_override,
        });
    }
    if !hours_reset {
        changes.hours_worked_delta = now.hours_worked - base.hours_worked;
    }
    if base.spent_day != now.spent_day
        || base.spent_today != now.spent_today
        || base.nudges_today != now.nudges_today
    {
        let rolled = base.spent_day != now.spent_day;
        changes.spending = Some(ticks::SpendChange {
            day_before: base.spent_day,
            day: now.spent_day,
            spent_today: if rolled {
                now.spent_today
            } else {
                now.spent_today - base.spent_today
            },
            nudges_today: if rolled {
                now.nudges_today
            } else {
                now.nudges_today - base.nudges_today
            },
        });
    }
    changes
}

/// Inserts the city into `active_cities` if it is absent.
///
/// # Errors
///
/// Returns an error when the insert fails.
pub async fn mark_active(tx: &mut Tx, city: i64) -> anyhow::Result<()> {
    terra_db::cities::mark_active(tx, city_id(city)).await?;
    Ok(())
}

/// Drops the city when it has no avatars and no members.
///
/// # Errors
///
/// Returns an error when the delete fails.
pub async fn drop_if_empty(tx: &mut Tx, city: i64) -> anyhow::Result<()> {
    ticks::drop_if_empty(tx, city_id(city)).await?;
    Ok(())
}

/// Upserts a visit and returns the new visit count.
///
/// # Errors
///
/// Returns an error when the write fails.
pub async fn bump_familiarity(
    tx: &mut Tx,
    account: Uuid,
    place: &str,
    level: i16,
    at: DateTime<Utc>,
) -> anyhow::Result<i32> {
    Ok(ticks::bump_familiarity(tx, AccountId::from_uuid(account), place, level, at).await?)
}

/// Inserts a stamp. Returns true when it was new.
///
/// # Errors
///
/// Returns an error when the write fails.
pub async fn insert_stamp(
    tx: &mut Tx,
    account: Uuid,
    city: i64,
    stamp: &str,
) -> anyhow::Result<bool> {
    Ok(
        terra_db::bond::insert_stamp(tx, AccountId::from_uuid(account), city_id(city), stamp)
            .await?,
    )
}

/// Records a meeting and returns the new meet count.
///
/// # Errors
///
/// Returns an error when the write fails.
pub async fn bump_friendship(
    tx: &mut Tx,
    a: Uuid,
    b: Uuid,
    level: i16,
    at: DateTime<Utc>,
) -> anyhow::Result<i32> {
    Ok(ticks::bump_friendship(
        tx,
        AccountId::from_uuid(a),
        AccountId::from_uuid(b),
        level,
        at,
    )
    .await?)
}

/// Appends diary facts, assigning the next `seq` per account.
///
/// # Errors
///
/// Returns an error when an insert fails.
pub async fn append_diary(
    tx: &mut Tx,
    day: NaiveDate,
    facts: &[(AccountId, Value)],
) -> anyhow::Result<()> {
    Ok(ticks::append_diary(tx, day, facts).await?)
}

/// Inserts notification rows with ids derived from the city-hour.
///
/// # Errors
///
/// Returns an error when an insert fails.
pub async fn insert_notices(
    tx: &mut Tx,
    city: i64,
    hour: DateTime<Utc>,
    notices: &[crate::ctx::Notice],
) -> anyhow::Result<()> {
    for (index, notice) in notices.iter().enumerate() {
        ticks::insert_notice(
            tx,
            crate::idem::notice_id(city, hour, index),
            notice.account,
            &notice.kind,
            &notice.payload,
        )
        .await?;
    }
    Ok(())
}

/// Upserts `city_hourly`.
///
/// # Errors
///
/// Returns an error when the write fails.
pub async fn record_hourly(
    tx: &mut Tx,
    city: i64,
    hour: DateTime<Utc>,
    metrics: &Value,
) -> anyhow::Result<()> {
    terra_db::cities::record_hourly(tx, city_id(city), hour, metrics).await?;
    Ok(())
}

/// Result of one ledger post.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Posted {
    /// New transaction.
    Inserted,
    /// The idempotency key was already used; nothing moved.
    Replayed,
}

/// Posts one balanced transaction.
///
/// # Errors
///
/// [`DbError::InsufficientFunds`] when a debited account cannot cover the
/// line (the savepoint inside the post keeps the transaction usable), or any
/// other database error.
pub async fn post_tx(
    tx: &mut Tx,
    kind: LedgerKind,
    idem: Uuid,
    hour: DateTime<Utc>,
    city: i64,
    lines: &[(LedgerAccount, Coins)],
) -> Result<Posted, DbError> {
    let posted = terra_db::ledger::post_ex(
        tx,
        kind,
        Some(idem),
        Some(GameHour::containing(hour)),
        Some(city_id(city)),
        None,
        &serde_json::json!({}),
        lines,
    )
    .await?;
    Ok(if posted.inserted {
        Posted::Inserted
    } else {
        Posted::Replayed
    })
}

/// Active cities and the moment they became active.
///
/// # Errors
///
/// Returns an error when the query fails.
pub async fn active_cities(db: &Db) -> anyhow::Result<Vec<(i64, DateTime<Utc>)>> {
    let mut tx = db.begin().await?;
    let rows = terra_db::cities::active_cities(&mut tx).await?;
    tx.rollback().await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.city_id.get(), row.since))
        .collect())
}

/// `tick_runs` status for one city in a window.
///
/// # Errors
///
/// Returns an error when the query fails.
pub async fn run_statuses(
    db: &Db,
    city: i64,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> anyhow::Result<HashMap<DateTime<Utc>, String>> {
    let mut tx = db.begin().await?;
    let out = ticks::run_statuses(&mut tx, city_id(city), from, to).await?;
    tx.rollback().await?;
    Ok(out)
}

/// Global gauges refreshed by the scheduler.
///
/// # Errors
///
/// Returns an error when a query fails.
pub async fn gauges(db: &Db) -> anyhow::Result<Gauges> {
    let mut tx = db.begin().await?;
    let out = ticks::gauges(&mut tx).await?;
    tx.rollback().await?;
    Ok(out)
}

/// Deletes expired operational rows. `now` is real UTC.
///
/// # Errors
///
/// Returns an error when the function fails.
pub async fn purge_old(db: &Db, now: DateTime<Utc>) -> anyhow::Result<()> {
    let mut tx = db.begin().await?;
    terra_db::ops::purge_old(&mut tx, now).await?;
    tx.commit().await?;
    Ok(())
}

/// Latest reality snapshot for a country.
///
/// # Errors
///
/// Returns an error when the query fails.
pub async fn latest_reality(db: &Db, country: &str) -> anyhow::Result<Option<Value>> {
    let mut tx = db.begin().await?;
    let out = ticks::latest_reality(&mut tx, country).await?;
    tx.rollback().await?;
    Ok(out)
}

/// Builds visit places and the NPC competitor map from POIs and businesses.
#[must_use]
pub fn assemble_places(
    pois: &[PoiRow],
    businesses: &[BusinessRow],
) -> (Vec<Place>, HashMap<BusinessCategory, Vec<Competitor>>) {
    let taken: HashSet<&str> = businesses
        .iter()
        .filter_map(|business| business.origin_poi_id.as_deref())
        .collect();
    let mut places = Vec::new();
    let mut competitors: HashMap<BusinessCategory, Vec<Competitor>> = HashMap::new();
    for poi in pois {
        if taken.contains(poi.poi_id.as_str()) {
            continue;
        }
        let category = poi.category.as_deref().and_then(|value| value.parse().ok());
        let civic_kind = poi
            .civic_kind
            .as_deref()
            .and_then(|value| value.parse().ok());
        if let Some(category) = category {
            competitors.entry(category).or_default().push(Competitor {
                place_id: poi.poi_id.clone(),
                category,
                lon: poi.lon,
                lat: poi.lat,
            });
        }
        places.push(Place {
            id: poi.poi_id.clone(),
            category,
            civic_kind,
            osm_key: poi.osm_key.clone(),
            osm_value: poi.osm_value.clone(),
            lon: poi.lon,
            lat: poi.lat,
            business_id: None,
            owner: None,
            price_level: PriceLevel::Standard,
            hours: None,
            frozen: false,
            outdoor: is_outdoor(&poi.osm_key, &poi.osm_value),
        });
    }
    for business in businesses {
        if business.frozen {
            continue;
        }
        places.push(Place {
            id: business.business_id.to_string(),
            category: Some(business.category),
            civic_kind: None,
            osm_key: String::new(),
            osm_value: String::new(),
            lon: business.lon,
            lat: business.lat,
            business_id: Some(business.business_id),
            owner: Some(business.owner),
            price_level: business.price_level,
            hours: Some(business.hours),
            frozen: false,
            outdoor: false,
        });
    }
    (places, competitors)
}

fn is_outdoor(osm_key: &str, osm_value: &str) -> bool {
    matches!(
        (osm_key, osm_value),
        ("leisure", "park" | "nature_reserve" | "garden" | "pitch")
            | ("tourism", "viewpoint" | "picnic_site")
            | ("natural", _)
    )
}
