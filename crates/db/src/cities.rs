//! Per-city rules, membership, and hourly metrics.
//!
//! [`ensure_state`] creates the row from caller-supplied defaults the first
//! time a city is touched. Those defaults come from config
//! (`economy.default_taxes`, `civic.levers`, `housing.vacancy.base_rate`).

use crate::encode::row;
use chrono::{DateTime, Utc};
use serde_json::Value;
use terra_core::domain::{AccountId, CityId};

use crate::Tx;
use crate::error::{DbError, map_sql};

/// One `game.city_state` row.
#[derive(Debug, Clone)]
pub struct CityState {
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `members`. Owners of a non-bankrupt holding.
    pub members: i32,
    /// Column `property_tax_rate`. Yearly fraction of value.
    pub property_tax_rate: f64,
    /// Column `sales_tax_rate`.
    pub sales_tax_rate: f64,
    /// Column `zoning`.
    pub zoning: Value,
    /// Column `inactivity_n`.
    pub inactivity_n: i16,
    /// Column `npc_council`.
    pub npc_council: bool,
    /// Column `budget`. The council's split.
    pub budget: Value,
    /// Column `price_index`.
    pub price_index: f64,
    /// Column `wage_index`.
    pub wage_index: f64,
    /// Column `vacancy_rate`.
    pub vacancy_rate: f64,
    /// Column `updated_at`.
    pub updated_at: DateTime<Utc>,
    /// Column `budget_effects`. Separate from [`Self::budget`].
    pub budget_effects: Value,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(CityState {
    city_id,
    members,
    property_tax_rate,
    sales_tax_rate,
    zoning,
    inactivity_n,
    npc_council,
    budget,
    price_index,
    wage_index,
    vacancy_rate,
    updated_at,
    budget_effects,
    created_at
});

/// One `game.city_hourly` row.
#[derive(Debug, Clone)]
pub struct CityHour {
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `hour`.
    pub hour: DateTime<Utc>,
    /// Column `metrics`.
    pub metrics: Value,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(CityHour {
    city_id,
    hour,
    metrics,
    created_at
});

/// One `game.active_cities` row.
#[derive(Debug, Clone, Copy)]
pub struct ActiveCity {
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `since`.
    pub since: DateTime<Utc>,
}

row!(ActiveCity { city_id, since });

/// Config defaults used when [`ensure_state`] inserts a missing row.
#[derive(Debug, Clone)]
pub struct CityDefaults {
    /// `economy.default_taxes.property_rate_per_year`.
    pub property_tax_rate: f64,
    /// `economy.default_taxes.sales_rate`.
    pub sales_tax_rate: f64,
    /// `civic.levers.inactivity_n.default`.
    pub inactivity_n: i16,
    /// `housing.vacancy.base_rate`.
    pub vacancy_rate: f64,
    /// Council budget split. Stored as JSON.
    pub budget: Value,
    /// Allowed categories by landuse. Stored as JSON.
    pub zoning: Value,
    /// True until a player council takes office.
    pub npc_council: bool,
}

/// Values written by [`upsert_state`]. `members` and `budget_effects` stay.
#[derive(Debug, Clone)]
pub struct CityStateUpdate {
    /// Yearly property-tax fraction.
    pub property_tax_rate: f64,
    /// Sales-tax fraction.
    pub sales_tax_rate: f64,
    /// Zoning map.
    pub zoning: Value,
    /// Missed votes before a councillor is removed.
    pub inactivity_n: i16,
    /// Whether the council is still the NPC default.
    pub npc_council: bool,
    /// Budget split.
    pub budget: Value,
    /// Reality price index.
    pub price_index: f64,
    /// Reality wage index.
    pub wage_index: f64,
    /// Vacancy rate used for NPC units.
    pub vacancy_rate: f64,
}

const STATE_COLS: &str = "\
city_id, members, property_tax_rate, sales_tax_rate, zoning, inactivity_n,
npc_council, budget, price_index, wage_index, vacancy_rate, updated_at,
budget_effects, created_at";

/// The city row, if one has been created.
///
/// Reads `game.city_state`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn state(tx: &mut Tx<'_>, city_id: CityId) -> Result<Option<CityState>, DbError> {
    crate::encode::query_as::<CityState>(&format!(
        "select {STATE_COLS} from game.city_state where city_id = $1"
    ))
    .bind(city_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Inserts defaults when the city has no row, then returns the row.
///
/// Writes `game.city_state` only when the row is missing. An existing row is
/// not locked and is not changed.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn ensure_state(
    tx: &mut Tx<'_>,
    city_id: CityId,
    defaults: &CityDefaults,
) -> Result<CityState, DbError> {
    crate::encode::query(
        "insert into game.city_state
            (city_id, property_tax_rate, sales_tax_rate, inactivity_n, vacancy_rate,
             budget, zoning, npc_council)
         values ($1, $2, $3, $4, $5, $6, $7, $8)
         on conflict (city_id) do nothing",
    )
    .bind(city_id)
    .bind(defaults.property_tax_rate)
    .bind(defaults.sales_tax_rate)
    .bind(defaults.inactivity_n)
    .bind(defaults.vacancy_rate)
    .bind(&defaults.budget)
    .bind(&defaults.zoning)
    .bind(defaults.npc_council)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    state(tx, city_id).await?.ok_or(DbError::NotFound)
}

/// Inserts or overwrites the levers and indexes.
///
/// Writes `game.city_state`. Locks the row on conflict. Does not change
/// `members` or `budget_effects`.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn upsert_state(
    tx: &mut Tx<'_>,
    city_id: CityId,
    update: &CityStateUpdate,
) -> Result<CityState, DbError> {
    crate::encode::query_as::<CityState>(&format!(
        "insert into game.city_state
            (city_id, property_tax_rate, sales_tax_rate, zoning, inactivity_n, npc_council,
             budget, price_index, wage_index, vacancy_rate)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         on conflict (city_id) do update set
            property_tax_rate = excluded.property_tax_rate,
            sales_tax_rate = excluded.sales_tax_rate,
            zoning = excluded.zoning,
            inactivity_n = excluded.inactivity_n,
            npc_council = excluded.npc_council,
            budget = excluded.budget,
            price_index = excluded.price_index,
            wage_index = excluded.wage_index,
            vacancy_rate = excluded.vacancy_rate,
            updated_at = now()
         returning {STATE_COLS}"
    ))
    .bind(city_id)
    .bind(update.property_tax_rate)
    .bind(update.sales_tax_rate)
    .bind(&update.zoning)
    .bind(update.inactivity_n)
    .bind(update.npc_council)
    .bind(&update.budget)
    .bind(update.price_index)
    .bind(update.wage_index)
    .bind(update.vacancy_rate)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Replaces `budget_effects`.
///
/// Writes `game.city_state`. Locks the row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the city has no state row.
pub async fn set_budget_effects(
    tx: &mut Tx<'_>,
    city_id: CityId,
    effects: &Value,
) -> Result<(), DbError> {
    let result = crate::encode::query(
        "update game.city_state
         set budget_effects = $2, updated_at = now()
         where city_id = $1",
    )
    .bind(city_id)
    .bind(effects)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if result.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

/// Inserts or replaces one hourly metrics sample.
///
/// Writes `game.city_hourly`. Locks the conflicting row on update.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn record_hourly(
    tx: &mut Tx<'_>,
    city_id: CityId,
    hour: DateTime<Utc>,
    metrics: &Value,
) -> Result<(), DbError> {
    crate::encode::query(
        "insert into game.city_hourly (city_id, hour, metrics)
         values ($1, $2, $3)
         on conflict (city_id, hour) do update set metrics = excluded.metrics",
    )
    .bind(city_id)
    .bind(hour)
    .bind(metrics)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// Cities the scheduler should tick.
///
/// Reads `game.active_cities`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn active_cities(tx: &mut Tx<'_>) -> Result<Vec<ActiveCity>, DbError> {
    crate::encode::query_as("select city_id, since from game.active_cities order by city_id")
        .fetch_all(tx.as_executor())
        .await
        .map_err(map_sql)
}

/// Marks a city active. A repeat keeps the original `since`.
///
/// Writes `game.active_cities`. Does not lock an existing row (`do nothing`).
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn mark_active(tx: &mut Tx<'_>, city_id: CityId) -> Result<(), DbError> {
    crate::encode::query(
        "insert into game.active_cities (city_id) values ($1) on conflict (city_id) do nothing",
    )
    .bind(city_id)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// Accounts that own at least one `owned` holding in the city.
///
/// Reads `game.holdings`. Does not lock. This is the civic definition of a member.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn members(tx: &mut Tx<'_>, city_id: CityId) -> Result<Vec<AccountId>, DbError> {
    let ids: Vec<uuid::Uuid> = crate::encode::query_scalar(
        "select distinct owner from game.holdings
         where city_id = $1 and status = 'owned' and owner is not null
         order by owner",
    )
    .bind(city_id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(ids.into_iter().map(AccountId::from_uuid).collect())
}

/// Sets `city_state.members` to the count of [`members`].
///
/// Writes `game.city_state`. Locks the state row. Does not create it.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the city has no state row.
pub async fn recompute_members(tx: &mut Tx<'_>, city_id: CityId) -> Result<i32, DbError> {
    let members: Option<i32> = crate::encode::query_scalar(
        "update game.city_state
         set members = (
                 select count(distinct owner)::int
                 from game.holdings
                 where city_id = $1 and status = 'owned' and owner is not null
             ),
             updated_at = now()
         where city_id = $1
         returning members",
    )
    .bind(city_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    members.ok_or(DbError::NotFound)
}
