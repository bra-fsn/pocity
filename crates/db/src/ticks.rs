//! Repository functions for the hourly city tick.
//!
//! The tick opens one transaction per city-hour and runs its stages inside it
//! ([`crate::Tx::from_transaction`]). Everything it reads or writes goes
//! through this module, [`crate::tick_world`] and [`crate::tick_civic`].
//!
//! # Concurrent writers
//!
//! The api changes rows while a city-hour runs, and the tick works on a copy
//! loaded earlier. A city-wide lock held for the hour would stop the api, so
//! the writes here never replace a row from the tick's copy. They either
//! apply a **delta** (`damage = damage + $d`, clamped), or are **compare and
//! set** (`... where owner is not distinct from $expected`), and report
//! whether the row still matched. A caller that gets `false` skips the row.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use sqlx::Row;
use terra_core::domain::{
    AccountId, ActivityKind, BusinessCategory, BusinessId, CityId, Hobby, Housing, Needs,
    Seniority, Training, Traits, TravelState,
};
use uuid::Uuid;

use crate::Tx;
use crate::error::{DbError, map_sql};

fn q(sql: &str) -> sqlx::query::Query<'_, sqlx::Postgres, sqlx::postgres::PgArguments> {
    sqlx::query(sql)
}

fn bad(text: String) -> DbError {
    DbError::Constraint(text)
}

// ---------------------------------------------------------------------------
// tick_runs
// ---------------------------------------------------------------------------

/// Who owns the city-hour row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claim {
    /// This worker should run the stages. The token identifies this claim:
    /// [`heartbeat`] and [`mark_done`] require it.
    Own(Uuid),
    /// The hour is already `done`.
    Done,
    /// Another worker's `running` row is still fresh.
    Busy,
}

/// Minutes without a heartbeat after which a `running` row can be taken over.
pub const RUN_STALE_MINUTES: i64 = 10;

/// True when the game tables the tick needs are present.
///
/// # Errors
///
/// [`DbError::Sql`] when the probe fails.
pub async fn schema_ready(tx: &mut Tx<'_>) -> Result<bool, DbError> {
    q("select to_regclass('game.tick_runs') is not null
          and to_regclass('game.avatars') is not null
          and to_regclass('game.city_state') is not null
          and to_regclass('game.diary_facts') is not null
          and to_regprocedure('game.post_tx(text,uuid,timestamptz,bigint,text,jsonb,text[],bigint[])') is not null")
        .fetch_one(tx.as_executor())
        .await
        .map_err(map_sql)?
        .try_get::<bool, _>(0)
        .map_err(map_sql)
}

/// Inserts or takes over `tick_runs` for this city-hour.
///
/// A `failed` row, or a `running` row whose `started_at` is older than
/// [`RUN_STALE_MINUTES`] (the owner [`heartbeat`]s it), is taken over. Locks
/// the row.
///
/// # Errors
///
/// [`DbError::Sql`] on a read or write failure.
pub async fn claim_run(
    tx: &mut Tx<'_>,
    city: CityId,
    hour: DateTime<Utc>,
) -> Result<Claim, DbError> {
    let token = Uuid::now_v7();
    let row = q(
        "select status, started_at < now() - make_interval(mins => $3::int) as stale
         from game.tick_runs where city_id = $1 and hour = $2 for update",
    )
    .bind(city.get())
    .bind(hour)
    .bind(i32::try_from(RUN_STALE_MINUTES).unwrap_or(10))
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if let Some(row) = row {
        let status: String = row.try_get("status").map_err(map_sql)?;
        let stale: bool = row.try_get("stale").map_err(map_sql)?;
        if status == "done" {
            return Ok(Claim::Done);
        }
        if status == "failed" || stale {
            q("update game.tick_runs
               set status = 'running', started_at = now(), finished_at = null, error = null,
                   run_token = $3
               where city_id = $1 and hour = $2")
            .bind(city.get())
            .bind(hour)
            .bind(token)
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?;
            return Ok(Claim::Own(token));
        }
        return Ok(Claim::Busy);
    }
    let inserted = q(
        "insert into game.tick_runs (city_id, hour, started_at, status, run_token)
         values ($1, $2, now(), 'running', $3) on conflict do nothing",
    )
    .bind(city.get())
    .bind(hour)
    .bind(token)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(if inserted.rows_affected() == 0 {
        Claim::Busy
    } else {
        Claim::Own(token)
    })
}

/// Refreshes `started_at` of a `running` row so nobody takes it over.
///
/// Call it from a separate short transaction while the city-hour runs.
/// Returns false when the row is no longer `running` under this `token`
/// (another worker took it over, or it finished): the caller should stop.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn heartbeat(
    tx: &mut Tx<'_>,
    city: CityId,
    hour: DateTime<Utc>,
    token: Uuid,
) -> Result<bool, DbError> {
    let done = q("update game.tick_runs set started_at = now()
         where city_id = $1 and hour = $2 and status = 'running' and run_token = $3")
    .bind(city.get())
    .bind(hour)
    .bind(token)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(done.rows_affected() > 0)
}

/// True when the previous hour has a row that is not `done`.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn previous_blocks(
    tx: &mut Tx<'_>,
    city: CityId,
    hour: DateTime<Utc>,
) -> Result<bool, DbError> {
    let Some(prev) = hour.checked_sub_signed(chrono::TimeDelta::hours(1)) else {
        return Ok(false);
    };
    let status: Option<String> =
        q("select status from game.tick_runs where city_id = $1 and hour = $2")
            .bind(city.get())
            .bind(prev)
            .fetch_optional(tx.as_executor())
            .await
            .map_err(map_sql)?
            .map(|row| row.try_get("status"))
            .transpose()
            .map_err(map_sql)?;
    Ok(matches!(status, Some(value) if value != "done"))
}

/// Marks the run `done` inside the city-hour transaction, when it is still
/// `running` under `token`. Call it right before the commit: the update waits
/// for a concurrent takeover and then fails, so a run whose claim was lost
/// cannot commit its stage writes.
///
/// # Errors
///
/// [`DbError::NotFound`] when the row is missing, was taken over, or already
/// finished.
pub async fn mark_done(
    tx: &mut Tx<'_>,
    city: CityId,
    hour: DateTime<Utc>,
    token: Uuid,
) -> Result<(), DbError> {
    let done = q(
        "update game.tick_runs set status = 'done', finished_at = now(), error = null
         where city_id = $1 and hour = $2 and status = 'running' and run_token = $3",
    )
    .bind(city.get())
    .bind(hour)
    .bind(token)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Marks the run `failed` after the work transaction has rolled back. A run
/// that was taken over (another token) is left alone.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn mark_failed(
    tx: &mut Tx<'_>,
    city: CityId,
    hour: DateTime<Utc>,
    token: Uuid,
    error: &str,
) -> Result<(), DbError> {
    let trimmed: String = error.chars().take(500).collect();
    q(
        "update game.tick_runs set status = 'failed', finished_at = now(), error = $3
       where city_id = $1 and hour = $2 and run_token = $4 and status = 'running'",
    )
    .bind(city.get())
    .bind(hour)
    .bind(trimmed)
    .bind(token)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// `tick_runs` status for one city in a window (inclusive).
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn run_statuses(
    tx: &mut Tx<'_>,
    city: CityId,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<HashMap<DateTime<Utc>, String>, DbError> {
    let rows = q("select hour, status from game.tick_runs
                  where city_id = $1 and hour >= $2 and hour <= $3")
    .bind(city.get())
    .bind(from)
    .bind(to)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let mut out = HashMap::new();
    for row in rows {
        out.insert(
            row.try_get("hour").map_err(map_sql)?,
            row.try_get("status").map_err(map_sql)?,
        );
    }
    Ok(out)
}

/// Global gauges refreshed by the scheduler.
#[derive(Debug, Clone)]
pub struct Gauges {
    /// Coin supply in centi-coins.
    pub supply: i64,
    /// Open auctions.
    pub auctions_open: i64,
    /// Bankrupt plots.
    pub bankrupt_plots: i64,
    /// Avatar counts by housing wire value.
    pub housing: Vec<(String, i64)>,
}

/// Reads the scheduler gauges. Supply comes from `game.coin_supply()`:
/// `system:*` accounts keep no balance row.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn gauges(tx: &mut Tx<'_>) -> Result<Gauges, DbError> {
    let supply = crate::ledger::coin_supply(tx).await?.centi();
    let auctions_open: i64 = q("select count(*) from game.auctions where status = 'open'")
        .fetch_one(tx.as_executor())
        .await
        .map_err(map_sql)?
        .try_get(0)
        .map_err(map_sql)?;
    let bankrupt_plots: i64 = q("select count(*) from game.holdings where status = 'bankrupt'")
        .fetch_one(tx.as_executor())
        .await
        .map_err(map_sql)?
        .try_get(0)
        .map_err(map_sql)?;
    let housing = crate::avatars::count_by_housing(tx)
        .await?
        .into_iter()
        .map(|row| (row.housing.as_str().to_owned(), row.count))
        .collect();
    Ok(Gauges {
        supply,
        auctions_open,
        bankrupt_plots,
        housing,
    })
}

// ---------------------------------------------------------------------------
// City facts
// ---------------------------------------------------------------------------

/// Registry facts and `city_state` for one city.
#[derive(Debug, Clone)]
pub struct CityRow {
    /// Local name.
    pub name: String,
    /// ISO country code, trimmed.
    pub country: String,
    /// IANA zone.
    pub tz: String,
    /// Centre longitude.
    pub lon: f64,
    /// Centre latitude.
    pub lat: f64,
    /// People, or the area fallback.
    pub population: f64,
    /// Area in km2.
    pub area_km2: f64,
    /// `city_state.members`.
    pub members: i32,
    /// Price index.
    pub price_index: f64,
    /// Wage index.
    pub wage_index: f64,
    /// Vacancy.
    pub vacancy_rate: f64,
    /// Property tax.
    pub property_tax_rate: f64,
    /// Sales tax.
    pub sales_tax_rate: f64,
    /// Budget JSON.
    pub budget: Value,
    /// Budget effects JSON.
    pub budget_effects: Value,
}

/// Loads registry facts and `city_state`.
///
/// # Errors
///
/// [`DbError::NotFound`] when the city is not in the registry or has no state.
pub async fn load_city(tx: &mut Tx<'_>, city: CityId) -> Result<CityRow, DbError> {
    let row = q("select c.name, c.country, c.tz,
                ST_X(c.center) as lon, ST_Y(c.center) as lat,
                c.population,
                ST_Area(c.geom::geography) / 1000000.0 as area_km2,
                s.members, s.price_index, s.wage_index, s.vacancy_rate,
                s.property_tax_rate, s.sales_tax_rate, s.budget, s.budget_effects
         from registry.cities c
         join game.city_state s on s.city_id = c.city_id
         where c.city_id = $1")
    .bind(city.get())
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?
    .ok_or(DbError::NotFound)?;
    let population: Option<i32> = row.try_get("population").map_err(map_sql)?;
    let area_km2: f64 = row.try_get("area_km2").map_err(map_sql)?;
    let population = match population {
        Some(people) if people > 0 => f64::from(people),
        _ => (area_km2 * 1000.0).min(2_000_000.0),
    };
    let country: String = row.try_get("country").map_err(map_sql)?;
    Ok(CityRow {
        name: row.try_get("name").map_err(map_sql)?,
        country: country.trim().to_owned(),
        tz: row.try_get("tz").map_err(map_sql)?,
        lon: row.try_get("lon").map_err(map_sql)?,
        lat: row.try_get("lat").map_err(map_sql)?,
        population,
        area_km2,
        members: row.try_get("members").map_err(map_sql)?,
        price_index: row.try_get("price_index").map_err(map_sql)?,
        wage_index: row.try_get("wage_index").map_err(map_sql)?,
        vacancy_rate: row.try_get("vacancy_rate").map_err(map_sql)?,
        property_tax_rate: row.try_get("property_tax_rate").map_err(map_sql)?,
        sales_tax_rate: row.try_get("sales_tax_rate").map_err(map_sql)?,
        budget: row.try_get("budget").map_err(map_sql)?,
        budget_effects: row.try_get("budget_effects").map_err(map_sql)?,
    })
}

/// Writes the compounded indexes.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn set_indices(
    tx: &mut Tx<'_>,
    city: CityId,
    price: f64,
    wage: f64,
) -> Result<(), DbError> {
    q(
        "update game.city_state set price_index = $2, wage_index = $3, updated_at = now()
       where city_id = $1",
    )
    .bind(city.get())
    .bind(price)
    .bind(wage)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// City centre, or `None` when the registry has no such city.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn city_centre(tx: &mut Tx<'_>, city: CityId) -> Result<Option<(f64, f64)>, DbError> {
    let row = q("select ST_X(center) as lon, ST_Y(center) as lat
                 from registry.cities where city_id = $1")
    .bind(city.get())
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    row.map(|row| {
        Ok((
            row.try_get("lon").map_err(map_sql)?,
            row.try_get("lat").map_err(map_sql)?,
        ))
    })
    .transpose()
}

/// Drops the city from `active_cities` when it has no avatars and no members.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn drop_if_empty(tx: &mut Tx<'_>, city: CityId) -> Result<(), DbError> {
    q("delete from game.active_cities
       where city_id = $1
         and not exists (select 1 from game.avatars where city_id = $1)
         and coalesce((select members from game.city_state where city_id = $1), 0) = 0")
    .bind(city.get())
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// Counts used by the metrics object: listings, open auctions, bankrupt plots.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn load_counts(tx: &mut Tx<'_>, city: CityId) -> Result<(i64, i64, i64), DbError> {
    let listings: i64 = q("select count(*) from game.market_listings as l
         join game.holdings as h on h.plot_id = l.plot_id where h.city_id = $1")
    .bind(city.get())
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)?
    .try_get(0)
    .map_err(map_sql)?;
    let auctions: i64 =
        q("select count(*) from game.auctions where city_id = $1 and status = 'open'")
            .bind(city.get())
            .fetch_one(tx.as_executor())
            .await
            .map_err(map_sql)?
            .try_get(0)
            .map_err(map_sql)?;
    let bankrupt: i64 =
        q("select count(*) from game.holdings where city_id = $1 and status = 'bankrupt'")
            .bind(city.get())
            .fetch_one(tx.as_executor())
            .await
            .map_err(map_sql)?
            .try_get(0)
            .map_err(map_sql)?;
    Ok((listings, auctions, bankrupt))
}

// ---------------------------------------------------------------------------
// Avatars
// ---------------------------------------------------------------------------

/// An avatar as the tick loads it.
#[derive(Debug, Clone)]
pub struct TickAvatar {
    /// Account.
    pub account_id: AccountId,
    /// `accounts.status = 'suspended'`.
    pub suspended: bool,
    /// Current city.
    pub city_id: CityId,
    /// Longitude.
    pub lon: f64,
    /// Latitude.
    pub lat: f64,
    /// Home plot.
    pub home_plot_id: Option<String>,
    /// Housing.
    pub housing: Housing,
    /// Profession.
    pub profession: String,
    /// Seniority.
    pub seniority: Seniority,
    /// Hours worked.
    pub hours_worked: i32,
    /// School, when attending.
    pub training: Option<Training>,
    /// NPC workplace.
    pub workplace_poi_id: Option<String>,
    /// Player-business workplace.
    pub workplace_business_id: Option<BusinessId>,
    /// Wage override, centi-coins per hour.
    pub wage_override: Option<i64>,
    /// Needs.
    pub needs: Needs,
    /// Traits.
    pub traits: Traits,
    /// Hobbies.
    pub hobbies: Vec<Hobby>,
    /// Daily budget.
    pub daily_budget: i64,
    /// Trip.
    pub travel: Option<TravelState>,
    /// Current step kind.
    pub activity_kind: Option<ActivityKind>,
    /// Step place.
    pub activity_place: Option<String>,
    /// Step longitude.
    pub activity_lon: f64,
    /// Step latitude.
    pub activity_lat: f64,
    /// Step end.
    pub activity_until: Option<DateTime<Utc>>,
    /// Local day of `spent_today`.
    pub spent_day: Option<NaiveDate>,
    /// Spent today.
    pub spent_today: i64,
    /// Nudges today.
    pub nudges_today: i16,
}

/// Avatars whose current city is `city`, ordered by account id.
///
/// # Errors
///
/// [`DbError::Constraint`] when a stored value does not decode, or
/// [`DbError::Sql`].
pub async fn load_avatars(tx: &mut Tx<'_>, city: CityId) -> Result<Vec<TickAvatar>, DbError> {
    let rows = q(
        "select a.account_id, ac.status, a.city_id, a.lon, a.lat, a.home_plot_id,
                a.housing, a.profession, a.seniority, a.hours_worked, a.training,
                a.workplace_poi_id, a.workplace_business_id, a.wage_override,
                a.needs, a.traits, a.hobbies, a.daily_budget, a.travel, a.activity,
                a.spent_day, a.spent_today, a.nudges_today
         from game.avatars a
         join game.accounts ac on ac.account_id = a.account_id
         where a.city_id = $1
         order by a.account_id",
    )
    .bind(city.get())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter().map(decode_avatar).collect()
}

fn decode_avatar(row: &sqlx::postgres::PgRow) -> Result<TickAvatar, DbError> {
    let g = map_sql;
    let status: String = row.try_get("status").map_err(g)?;
    let housing: String = row.try_get("housing").map_err(g)?;
    let seniority: String = row.try_get("seniority").map_err(g)?;
    let needs: Value = row.try_get("needs").map_err(g)?;
    let traits: Value = row.try_get("traits").map_err(g)?;
    let hobbies: Vec<String> = row.try_get("hobbies").map_err(g)?;
    let training: Option<Value> = row.try_get("training").map_err(g)?;
    let travel: Option<Value> = row.try_get("travel").map_err(g)?;
    let activity: Value = row.try_get("activity").map_err(g)?;
    let step = decode_activity(&activity)?;
    let hobbies = hobbies
        .iter()
        .map(|hobby| {
            hobby
                .parse::<Hobby>()
                .map_err(|_| bad(format!("unknown hobby {hobby}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let json = |err: serde_json::Error| bad(format!("avatar json: {err}"));
    Ok(TickAvatar {
        account_id: AccountId::from_uuid(row.try_get("account_id").map_err(g)?),
        suspended: status == "suspended",
        city_id: CityId::new(row.try_get("city_id").map_err(g)?),
        lon: row.try_get("lon").map_err(g)?,
        lat: row.try_get("lat").map_err(g)?,
        home_plot_id: row.try_get("home_plot_id").map_err(g)?,
        housing: housing
            .parse()
            .map_err(|_| bad(format!("unknown housing {housing}")))?,
        profession: row.try_get("profession").map_err(g)?,
        seniority: seniority
            .parse()
            .map_err(|_| bad(format!("unknown seniority {seniority}")))?,
        hours_worked: row.try_get("hours_worked").map_err(g)?,
        training: training
            .as_ref()
            .map(Training::from_stored)
            .transpose()
            .map_err(json)?
            .flatten(),
        workplace_poi_id: row.try_get("workplace_poi_id").map_err(g)?,
        workplace_business_id: row
            .try_get::<Option<Uuid>, _>("workplace_business_id")
            .map_err(g)?
            .map(BusinessId::from_uuid),
        wage_override: row.try_get("wage_override").map_err(g)?,
        needs: serde_json::from_value::<Needs>(needs).map_err(json)?,
        traits: serde_json::from_value::<Traits>(traits).unwrap_or_default(),
        hobbies,
        daily_budget: row.try_get("daily_budget").map_err(g)?,
        travel: travel
            .as_ref()
            .map(TravelState::from_stored)
            .transpose()
            .map_err(json)?
            .flatten(),
        activity_kind: step.as_ref().map(|step| step.kind),
        activity_place: step.as_ref().and_then(|step| step.place_id.clone()),
        activity_lon: step.as_ref().map_or(0.0, |step| step.lon),
        activity_lat: step.as_ref().map_or(0.0, |step| step.lat),
        activity_until: step.as_ref().map(|step| step.until),
        spent_day: row.try_get("spent_day").map_err(g)?,
        spent_today: row.try_get("spent_today").map_err(g)?,
        nudges_today: row.try_get("nudges_today").map_err(g)?,
    })
}

struct Step {
    kind: ActivityKind,
    place_id: Option<String>,
    lon: f64,
    lat: f64,
    until: DateTime<Utc>,
}

fn decode_activity(value: &Value) -> Result<Option<Step>, DbError> {
    if value.is_null() || value.as_object().is_some_and(serde_json::Map::is_empty) {
        return Ok(None);
    }
    let kind = value
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("activity is missing kind".to_owned()))?;
    let until = value
        .get("until")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("activity is missing until".to_owned()))?;
    Ok(Some(Step {
        kind: kind
            .parse()
            .map_err(|_| bad(format!("unknown activity {kind}")))?,
        place_id: value
            .get("place_id")
            .and_then(Value::as_str)
            .map(str::to_owned),
        lon: value.get("lon").and_then(Value::as_f64).unwrap_or(0.0),
        lat: value.get("lat").and_then(Value::as_f64).unwrap_or(0.0),
        until: until
            .parse()
            .map_err(|_| bad("activity until is not a timestamp".to_owned()))?,
    }))
}

/// What the tick changed on one avatar, as a diff against the row it loaded.
///
/// Every group is optional. [`write_avatar_changes`] applies each group so
/// that a concurrent api change to the same row is not undone.
#[derive(Debug, Clone, Default)]
pub struct AvatarChanges {
    /// Position and trip: arrival (`city_id`, `lon`, `lat`, `travel`) and the
    /// routine step. Compare and set on `travel`: skipped when the api
    /// started or ended a trip meanwhile.
    pub position: Option<PositionChange>,
    /// New minus old needs. Added to the stored needs and clamped to 0..=100.
    pub needs_delta: Option<(f32, f32, f32)>,
    /// New housing and home. Compare and set on the old pair.
    pub home: Option<HomeChange>,
    /// Job and school. Compare and set on the old values.
    pub job: Option<JobChange>,
    /// Hours worked since the load; added to the stored value.
    pub hours_worked_delta: i32,
    /// Spending counters.
    pub spending: Option<SpendChange>,
}

/// A routine step: kind, place, longitude, latitude, end.
pub type ActivityStep = (ActivityKind, Option<String>, f64, f64, DateTime<Utc>);

/// Position, trip and routine step.
#[derive(Debug, Clone)]
pub struct PositionChange {
    /// Trip as loaded, for the compare.
    pub travel_before: Option<TravelState>,
    /// New city.
    pub city_id: CityId,
    /// New longitude.
    pub lon: f64,
    /// New latitude.
    pub lat: f64,
    /// New trip.
    pub travel: Option<TravelState>,
    /// New step: kind, place, lon, lat, until.
    pub activity: Option<ActivityStep>,
}

/// Housing and home plot.
#[derive(Debug, Clone)]
pub struct HomeChange {
    /// Housing as loaded.
    pub housing_before: Housing,
    /// Home as loaded.
    pub home_before: Option<String>,
    /// New housing.
    pub housing: Housing,
    /// New home.
    pub home: Option<String>,
}

/// Profession, seniority, workplace, school and wage override.
#[derive(Debug, Clone)]
pub struct JobChange {
    /// Training as loaded, for the compare.
    pub training_before: Option<Training>,
    /// Workplace business as loaded, for the compare.
    pub workplace_business_before: Option<BusinessId>,
    /// Workplace POI as loaded, for the compare.
    pub workplace_poi_before: Option<String>,
    /// New profession.
    pub profession: String,
    /// New seniority.
    pub seniority: Seniority,
    /// Set `hours_worked` to this value (a graduate starts again at zero)
    /// instead of adding the delta.
    pub reset_hours: Option<i32>,
    /// New training.
    pub training: Option<Training>,
    /// New NPC workplace.
    pub workplace_poi_id: Option<String>,
    /// New player workplace.
    pub workplace_business_id: Option<BusinessId>,
    /// New wage override.
    pub wage_override: Option<i64>,
}

/// Daily spending counters.
#[derive(Debug, Clone)]
pub struct SpendChange {
    /// `spent_day` as loaded.
    pub day_before: Option<NaiveDate>,
    /// `spent_day` now.
    pub day: Option<NaiveDate>,
    /// New minus old `spent_today` (new value when the day rolled).
    pub spent_today: i64,
    /// New minus old `nudges_today` (new value when the day rolled).
    pub nudges_today: i16,
}

/// Applies [`AvatarChanges`]. Returns the groups skipped because the row no
/// longer matched what the tick loaded.
///
/// Writes only the changed columns of `game.avatars`. Locks the row for the
/// statement. The groups run in a fixed order.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
#[allow(clippy::too_many_lines)]
pub async fn write_avatar_changes(
    tx: &mut Tx<'_>,
    account: AccountId,
    changes: &AvatarChanges,
) -> Result<Vec<&'static str>, DbError> {
    let id = account.as_uuid();
    let mut skipped = Vec::new();
    if let Some(change) = &changes.position {
        let travel_before = opt_json(change.travel_before.as_ref())?;
        let travel = opt_json(change.travel.as_ref())?;
        let activity = match &change.activity {
            Some((kind, place, lon, lat, until)) => serde_json::json!({
                "kind": kind.as_str(), "place_id": place, "lon": lon, "lat": lat, "until": until,
            }),
            None => serde_json::json!({}),
        };
        let done = q("update game.avatars
             set city_id = $2, lon = $3, lat = $4, travel = $5, activity = $6
             where account_id = $1 and nullif(travel, 'null'::jsonb) is not distinct from $7")
        .bind(id)
        .bind(change.city_id.get())
        .bind(change.lon)
        .bind(change.lat)
        .bind(travel)
        .bind(activity)
        .bind(travel_before)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
        if done.rows_affected() == 0 {
            skipped.push("position");
        }
    }
    if let Some((food, rest, fun)) = changes.needs_delta {
        q("update game.avatars set needs = jsonb_build_object(
              'food', least(100.0, greatest(0.0, (needs->>'food')::float8 + $2)),
              'rest', least(100.0, greatest(0.0, (needs->>'rest')::float8 + $3)),
              'fun',  least(100.0, greatest(0.0, (needs->>'fun')::float8 + $4)))
           where account_id = $1")
        .bind(id)
        .bind(f64::from(food))
        .bind(f64::from(rest))
        .bind(f64::from(fun))
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    }
    if let Some(change) = &changes.home {
        let done = q("update game.avatars set housing = $2, home_plot_id = $3
             where account_id = $1 and housing = $4 and home_plot_id is not distinct from $5")
        .bind(id)
        .bind(change.housing.as_str())
        .bind(&change.home)
        .bind(change.housing_before.as_str())
        .bind(&change.home_before)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
        if done.rows_affected() == 0 {
            skipped.push("home");
        }
    }
    if let Some(job) = &changes.job {
        let done = q("update game.avatars set
                profession = $2, seniority = $3,
                hours_worked = case when $4::int is not null then $4::int else hours_worked end,
                training = $5, workplace_poi_id = $6, workplace_business_id = $7, wage_override = $8
             where account_id = $1
               and nullif(training, 'null'::jsonb) is not distinct from $9
               and workplace_business_id is not distinct from $10
               and workplace_poi_id is not distinct from $11")
        .bind(id)
        .bind(&job.profession)
        .bind(job.seniority.as_str())
        .bind(job.reset_hours)
        .bind(opt_json(job.training.as_ref())?)
        .bind(&job.workplace_poi_id)
        .bind(job.workplace_business_id.map(BusinessId::as_uuid))
        .bind(job.wage_override)
        .bind(opt_json(job.training_before.as_ref())?)
        .bind(job.workplace_business_before.map(BusinessId::as_uuid))
        .bind(&job.workplace_poi_before)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
        if done.rows_affected() == 0 {
            skipped.push("job");
        }
    }
    if changes.hours_worked_delta != 0 {
        q(
            "update game.avatars set hours_worked = greatest(0, hours_worked + $2)
           where account_id = $1",
        )
        .bind(id)
        .bind(changes.hours_worked_delta)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    }
    if let Some(spend) = &changes.spending {
        let done = if spend.day == spend.day_before {
            q("update game.avatars
               set spent_today = spent_today + $2, nudges_today = nudges_today + $3
               where account_id = $1 and spent_day is not distinct from $4")
            .bind(id)
            .bind(spend.spent_today)
            .bind(spend.nudges_today)
            .bind(spend.day_before)
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?
        } else {
            q("update game.avatars
               set spent_day = $5, spent_today = $2, nudges_today = $3
               where account_id = $1 and spent_day is not distinct from $4")
            .bind(id)
            .bind(spend.spent_today)
            .bind(spend.nudges_today)
            .bind(spend.day_before)
            .bind(spend.day)
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?
        };
        if done.rows_affected() == 0 {
            skipped.push("spending");
        }
    }
    Ok(skipped)
}

/// `None` binds SQL NULL, never the jsonb value `'null'` (see `avatars::opt_json`).
fn opt_json<T: serde::Serialize>(value: Option<&T>) -> Result<Option<Value>, DbError> {
    value
        .map(|value| serde_json::to_value(value).map_err(|err| bad(format!("avatar json: {err}"))))
        .transpose()
}

// ---------------------------------------------------------------------------
// Businesses, places, small lookups
// ---------------------------------------------------------------------------

/// An open player business, or a workplace an avatar points at.
#[derive(Debug, Clone)]
pub struct OpenBusiness {
    /// Id.
    pub business_id: BusinessId,
    /// Plot.
    pub plot_id: String,
    /// Owner.
    pub owner: AccountId,
    /// Category text.
    pub category: String,
    /// Price level text.
    pub price_level: String,
    /// Hours text.
    pub hours: String,
    /// Staff.
    pub staff: i16,
    /// Quality.
    pub quality: f32,
    /// Origin POI.
    pub origin_poi_id: Option<String>,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
    /// Plot is frozen.
    pub frozen: bool,
}

/// Open businesses in the city, plus any ids the caller still needs.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn load_open_businesses(
    tx: &mut Tx<'_>,
    city: CityId,
    extra: &[Uuid],
) -> Result<Vec<OpenBusiness>, DbError> {
    let rows = q(
        "select b.business_id, b.plot_id, b.owner, b.category, b.price_level, b.hours,
                b.staff, b.quality, b.origin_poi_id,
                ST_X(ST_Centroid(h.geom_frozen)) as lon,
                ST_Y(ST_Centroid(h.geom_frozen)) as lat,
                h.frozen as frozen
         from game.businesses b
         join game.holdings h on h.plot_id = b.plot_id
         where b.status = 'open' and (b.city_id = $1 or b.business_id = any($2))
         order by b.business_id",
    )
    .bind(city.get())
    .bind(extra)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok(OpenBusiness {
                business_id: BusinessId::from_uuid(row.try_get("business_id").map_err(map_sql)?),
                plot_id: row.try_get("plot_id").map_err(map_sql)?,
                owner: AccountId::from_uuid(row.try_get("owner").map_err(map_sql)?),
                category: row.try_get("category").map_err(map_sql)?,
                price_level: row.try_get("price_level").map_err(map_sql)?,
                hours: row.try_get("hours").map_err(map_sql)?,
                staff: row.try_get("staff").map_err(map_sql)?,
                quality: row.try_get("quality").map_err(map_sql)?,
                origin_poi_id: row.try_get("origin_poi_id").map_err(map_sql)?,
                lon: row.try_get("lon").map_err(map_sql)?,
                lat: row.try_get("lat").map_err(map_sql)?,
                frozen: row.try_get("frozen").map_err(map_sql)?,
            })
        })
        .collect()
}

/// A registry POI the routine can visit.
#[derive(Debug, Clone)]
pub struct PoiLoad {
    /// POI id.
    pub poi_id: String,
    /// Business category text.
    pub category: Option<String>,
    /// Civic kind text.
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

/// POIs inside the city polygon. Empty when the registry table is absent.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn load_pois(tx: &mut Tx<'_>, city: CityId) -> Result<Vec<PoiLoad>, DbError> {
    let ready: bool = q("select to_regclass('registry.pois') is not null")
        .fetch_one(tx.as_executor())
        .await
        .map_err(map_sql)?
        .try_get(0)
        .map_err(map_sql)?;
    if !ready {
        return Ok(Vec::new());
    }
    let rows = q(
        "select p.poi_id, p.category, p.civic_kind, p.osm_key, p.osm_value,
                ST_X(p.geom) as lon, ST_Y(p.geom) as lat
         from registry.pois p
         join registry.cities c on c.city_id = $1
         where p.geom && c.geom and ST_Intersects(p.geom, c.geom)
         order by p.poi_id",
    )
    .bind(city.get())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok(PoiLoad {
                poi_id: row.try_get("poi_id").map_err(map_sql)?,
                category: row.try_get("category").map_err(map_sql)?,
                civic_kind: row.try_get("civic_kind").map_err(map_sql)?,
                osm_key: row.try_get("osm_key").map_err(map_sql)?,
                osm_value: row.try_get("osm_value").map_err(map_sql)?,
                lon: row.try_get("lon").map_err(map_sql)?,
                lat: row.try_get("lat").map_err(map_sql)?,
            })
        })
        .collect()
}

/// Plot ids with `frozen = true` in this city.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn frozen_plots(tx: &mut Tx<'_>, city: CityId) -> Result<HashSet<String>, DbError> {
    let rows: Vec<String> = q("select plot_id from game.holdings where city_id = $1 and frozen")
        .bind(city.get())
        .fetch_all(tx.as_executor())
        .await
        .map_err(map_sql)?
        .iter()
        .map(|row| row.try_get("plot_id"))
        .collect::<Result<_, _>>()
        .map_err(map_sql)?;
    Ok(rows.into_iter().collect())
}

/// Familiarity as `(account, place, visits, level)`.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn load_familiarity(
    tx: &mut Tx<'_>,
    accounts: &[Uuid],
) -> Result<Vec<(AccountId, String, i32, i16)>, DbError> {
    if accounts.is_empty() {
        return Ok(Vec::new());
    }
    let rows = q("select account_id, place_id, visits, level
                  from game.place_familiarity where account_id = any($1)")
    .bind(accounts)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok((
                AccountId::from_uuid(row.try_get("account_id").map_err(map_sql)?),
                row.try_get("place_id").map_err(map_sql)?,
                row.try_get("visits").map_err(map_sql)?,
                row.try_get("level").map_err(map_sql)?,
            ))
        })
        .collect()
}

/// Stamps these accounts already hold in the city, as `(account, stamp)`.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn load_stamps(
    tx: &mut Tx<'_>,
    city: CityId,
    accounts: &[Uuid],
) -> Result<Vec<(AccountId, String)>, DbError> {
    if accounts.is_empty() {
        return Ok(Vec::new());
    }
    let rows = q("select account_id, stamp from game.stamps
                  where city_id = $1 and account_id = any($2)")
    .bind(city.get())
    .bind(accounts)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok((
                AccountId::from_uuid(row.try_get("account_id").map_err(map_sql)?),
                row.try_get("stamp").map_err(map_sql)?,
            ))
        })
        .collect()
}

/// Chosen daily options for the local date, as `(account, slot, chosen)`.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn load_choices(
    tx: &mut Tx<'_>,
    day: NaiveDate,
    accounts: &[Uuid],
) -> Result<Vec<(AccountId, String, String)>, DbError> {
    if accounts.is_empty() {
        return Ok(Vec::new());
    }
    let rows = q("select account_id, slot, chosen from game.daily_choices
                  where day = $1 and account_id = any($2) and chosen is not null")
    .bind(day)
    .bind(accounts)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok((
                AccountId::from_uuid(row.try_get("account_id").map_err(map_sql)?),
                row.try_get("slot").map_err(map_sql)?,
                row.try_get("chosen").map_err(map_sql)?,
            ))
        })
        .collect()
}

/// Friendships touching any of the accounts, as `(a, b, meets, level)`.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn load_friendships(
    tx: &mut Tx<'_>,
    accounts: &[Uuid],
) -> Result<Vec<(AccountId, AccountId, i32, i16)>, DbError> {
    if accounts.is_empty() {
        return Ok(Vec::new());
    }
    let rows = q("select a, b, meets, level from game.friendships
                  where a = any($1) or b = any($1)")
    .bind(accounts)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok((
                AccountId::from_uuid(row.try_get("a").map_err(map_sql)?),
                AccountId::from_uuid(row.try_get("b").map_err(map_sql)?),
                row.try_get("meets").map_err(map_sql)?,
                row.try_get("level").map_err(map_sql)?,
            ))
        })
        .collect()
}

/// Centroids for home plots. Empty when the registry has no buildings table.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn load_centroids(
    tx: &mut Tx<'_>,
    plots: &[String],
) -> Result<HashMap<String, (f64, f64)>, DbError> {
    let mut out = HashMap::new();
    if plots.is_empty() {
        return Ok(out);
    }
    let ready: bool = q("select to_regclass('registry.buildings') is not null")
        .fetch_one(tx.as_executor())
        .await
        .map_err(map_sql)?
        .try_get(0)
        .map_err(map_sql)?;
    if !ready {
        return Ok(out);
    }
    let rows = q(
        "select plot_id, ST_X(centroid) as lon, ST_Y(centroid) as lat
                  from registry.buildings where plot_id = any($1)",
    )
    .bind(plots)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    for row in rows {
        out.insert(
            row.try_get("plot_id").map_err(map_sql)?,
            (
                row.try_get("lon").map_err(map_sql)?,
                row.try_get("lat").map_err(map_sql)?,
            ),
        );
    }
    Ok(out)
}

/// Upserts a visit with the level the tick computed. Returns the new visit count.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn bump_familiarity(
    tx: &mut Tx<'_>,
    account: AccountId,
    place: &str,
    level: i16,
    at: DateTime<Utc>,
) -> Result<i32, DbError> {
    q(
        "insert into game.place_familiarity (account_id, place_id, visits, level, last_visit)
       values ($1, $2, 1, $3, $4)
       on conflict (account_id, place_id) do update
       set visits = game.place_familiarity.visits + 1, level = $3, last_visit = $4
       returning visits",
    )
    .bind(account.as_uuid())
    .bind(place)
    .bind(level)
    .bind(at)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)?
    .try_get(0)
    .map_err(map_sql)
}

/// Records a meeting with the level the tick computed. Returns the new count.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn bump_friendship(
    tx: &mut Tx<'_>,
    a: AccountId,
    b: AccountId,
    level: i16,
    at: DateTime<Utc>,
) -> Result<i32, DbError> {
    q(
        "insert into game.friendships (a, b, meets, level, last_meet)
       values ($1, $2, 1, $3, $4)
       on conflict (a, b) do update
       set meets = game.friendships.meets + 1, level = $3, last_meet = $4
       returning meets",
    )
    .bind(a.as_uuid())
    .bind(b.as_uuid())
    .bind(level)
    .bind(at)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)?
    .try_get(0)
    .map_err(map_sql)
}

/// Appends diary facts for one account and day, continuing the `seq`.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn append_diary(
    tx: &mut Tx<'_>,
    day: NaiveDate,
    facts: &[(AccountId, Value)],
) -> Result<(), DbError> {
    let mut order: Vec<AccountId> = Vec::new();
    let mut by_account: HashMap<AccountId, Vec<Value>> = HashMap::new();
    for (account, fact) in facts {
        by_account
            .entry(*account)
            .or_insert_with(|| {
                order.push(*account);
                Vec::new()
            })
            .push(fact.clone());
    }
    for account in order {
        if let Some(list) = by_account.get(&account) {
            crate::bond::append_facts(tx, account, day, list).await?;
        }
    }
    Ok(())
}

/// Inserts a notification with a caller-chosen id. A repeat id is ignored.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn insert_notice(
    tx: &mut Tx<'_>,
    id: Uuid,
    account: AccountId,
    kind: &str,
    payload: &Value,
) -> Result<(), DbError> {
    q(
        "insert into game.notifications (id, account_id, kind, payload)
       values ($1, $2, $3, $4) on conflict (id) do nothing",
    )
    .bind(id)
    .bind(account.as_uuid())
    .bind(kind)
    .bind(payload)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// Latest reality snapshot data for a country.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn latest_reality(tx: &mut Tx<'_>, country: &str) -> Result<Option<Value>, DbError> {
    Ok(crate::reality::latest_snapshot(tx, country)
        .await?
        .map(|snapshot| snapshot.data))
}

/// Category parse helper for callers that keep text categories.
#[must_use]
pub fn parse_category(text: &str) -> Option<BusinessCategory> {
    text.parse().ok()
}

/// Creates `city_state` from config defaults when the city has none. The
/// budget, zoning and council flag take the table defaults.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn ensure_city_state(
    tx: &mut Tx<'_>,
    city: CityId,
    property_tax: f64,
    sales_tax: f64,
    inactivity_n: i16,
    vacancy: f64,
) -> Result<(), DbError> {
    q("insert into game.city_state
          (city_id, property_tax_rate, sales_tax_rate, inactivity_n, vacancy_rate)
       values ($1, $2, $3, $4, $5)
       on conflict (city_id) do nothing")
    .bind(city.get())
    .bind(property_tax)
    .bind(sales_tax)
    .bind(inactivity_n)
    .bind(vacancy)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// A hash of what a city-hour wrote, for determinism tests.
///
/// Covers the hour's ledger (by idempotency key and lines, not by random
/// transaction id), the city's avatars, holdings, businesses, rentals, open
/// and settled auctions, mortgages, notifications (kind and payload) and the
/// `city_state` row. Reads only.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn fingerprint(
    tx: &mut Tx<'_>,
    city: CityId,
    hour: DateTime<Utc>,
) -> Result<String, DbError> {
    let row = q(
        "select md5(concat_ws('|',
           (select coalesce(string_agg(t.kind || ':' || coalesce(t.idem_key::text, '') || ':'
                      || (select string_agg(e.account || '=' || e.amount, ',' order by e.account)
                          from game.ledger_entries e where e.tx_id = t.tx_id),
                      ';' order by t.idem_key), '')
              from game.ledger_tx t where t.city_id = $1 and t.tick_hour = $2),
           (select coalesce(string_agg(a::text, ';' order by a.account_id), '')
              from game.avatars a where a.city_id = $1),
           (select coalesce(string_agg(h::text, ';' order by h.plot_id), '')
              from game.holdings h where h.city_id = $1),
           (select coalesce(string_agg(b.business_id::text || b.quality || b.status, ';'
                      order by b.business_id), '')
              from game.businesses b where b.city_id = $1),
           (select coalesce(string_agg(r.rental_id::text || r.status || coalesce(r.tenant::text, '')
                      || r.failed_days, ';' order by r.rental_id), '')
              from game.rentals r where r.city_id = $1),
           (select coalesce(string_agg(x.auction_id::text || x.status, ';' order by x.auction_id), '')
              from game.auctions x where x.city_id = $1),
           (select coalesce(string_agg(n.account_id::text || n.kind || n.payload::text, ';'
                      order by n.account_id, n.kind, n.payload::text), '')
              from game.notifications n
              where n.account_id in (select account_id from game.avatars where city_id = $1)),
           (select (s.members, s.property_tax_rate, s.sales_tax_rate, s.vacancy_rate, s.price_index,
                   s.wage_index, s.budget_effects, s.npc_council)::text
              from game.city_state s where s.city_id = $1)
         )) as print",
    )
    .bind(city.get())
    .bind(hour)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)?;
    row.try_get("print").map_err(map_sql)
}
