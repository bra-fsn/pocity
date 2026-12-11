//! Avatar state. One row per account.

use crate::encode::row;
use chrono::{DateTime, NaiveDate, Utc};
use futures::stream::BoxStream;
use futures::{StreamExt, TryStreamExt};
use serde::Serialize;
use serde_json::Value;
use sqlx::types::Json;
use terra_core::domain::{
    AccountId, Activity, BusinessId, CityId, Coins, Hobby, Housing, Needs, PlotId, PoiId,
    Seniority, Training, Traits, TravelState,
};
use uuid::Uuid;

use crate::Tx;
use crate::error::{DbError, map_sql};

/// One `game.avatars` row.
#[derive(Debug, Clone)]
pub struct Avatar {
    /// Column `account_id`.
    pub account_id: AccountId,
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `lon`.
    pub lon: f64,
    /// Column `lat`.
    pub lat: f64,
    /// Column `home_plot_id`.
    pub home_plot_id: Option<PlotId>,
    /// Column `housing`.
    pub housing: Housing,
    /// Column `profession`.
    pub profession: String,
    /// Column `seniority`.
    pub seniority: Seniority,
    /// Column `hours_worked`.
    pub hours_worked: i32,
    /// Column `training`. `null` and `{}` mean the avatar is not in school.
    pub training: Value,
    /// Column `workplace_poi_id`.
    pub workplace_poi_id: Option<PoiId>,
    /// Column `workplace_business_id`.
    pub workplace_business_id: Option<BusinessId>,
    /// Column `wage_override`, centi-coins per hour.
    pub wage_override: Option<Coins>,
    /// Column `needs`.
    pub needs: Json<Needs>,
    /// Column `traits`.
    pub traits: Json<Traits>,
    /// Column `hobbies`.
    pub hobbies: Vec<Hobby>,
    /// Column `daily_budget`.
    pub daily_budget: Coins,
    /// Column `travel`. `null` and `{}` mean the avatar is not travelling.
    pub travel: Value,
    /// Column `activity`. `{}` means no current step.
    pub activity: Value,
    /// Column `spent_day`. The local date `spent_today` and `nudges_today` belong to.
    pub spent_day: Option<NaiveDate>,
    /// Column `spent_today`.
    pub spent_today: Coins,
    /// Column `nudges_today`.
    pub nudges_today: i16,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(Avatar {
    account_id,
    city_id,
    lon,
    lat,
    home_plot_id,
    housing,
    profession,
    seniority,
    hours_worked,
    training,
    workplace_poi_id,
    workplace_business_id,
    wage_override,
    needs,
    traits,
    hobbies,
    daily_budget,
    travel,
    activity,
    spent_day,
    spent_today,
    nudges_today,
    created_at
});

impl Avatar {
    /// Decodes `training`.
    ///
    /// # Errors
    ///
    /// Returns the serde error when the object is present but malformed.
    pub fn training(&self) -> Result<Option<Training>, serde_json::Error> {
        Training::from_stored(&self.training)
    }

    /// Decodes `travel`.
    ///
    /// # Errors
    ///
    /// Returns the serde error when the object is present but malformed.
    pub fn travel(&self) -> Result<Option<TravelState>, serde_json::Error> {
        TravelState::from_stored(&self.travel)
    }

    /// Decodes `activity`.
    ///
    /// # Errors
    ///
    /// Returns the serde error when the object is present but malformed.
    pub fn activity(&self) -> Result<Option<Activity>, serde_json::Error> {
        Activity::from_stored(&self.activity)
    }
}

/// Fields required to insert an avatar. Other columns take their defaults.
#[derive(Debug, Clone)]
pub struct NewAvatar {
    /// Account the avatar belongs to.
    pub account_id: AccountId,
    /// City the avatar is in.
    pub city_id: CityId,
    /// Longitude.
    pub lon: f64,
    /// Latitude.
    pub lat: f64,
    /// Where the avatar sleeps.
    pub housing: Housing,
    /// Profession id from config.
    pub profession: String,
    /// Food, rest, and fun.
    pub needs: Needs,
    /// Up to the configured number of hobbies.
    pub hobbies: Vec<Hobby>,
    /// Discretionary cap for the local day.
    pub daily_budget: Coins,
    /// The NPC workplace, or `None` until one is picked.
    pub workplace_poi_id: Option<PoiId>,
}

/// How many avatars share a housing value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HousingCount {
    /// Column `housing`.
    pub housing: Housing,
    /// Number of avatars.
    pub count: i64,
}

row!(HousingCount { housing, count });

macro_rules! avatar_cols {
    () => {
        "account_id, city_id, lon, lat, home_plot_id, housing, profession, seniority, \
         hours_worked, training, workplace_poi_id, workplace_business_id, wage_override, \
         needs, traits, hobbies, daily_budget, travel, activity, spent_day, spent_today, \
         nudges_today, created_at"
    };
}

const AVATAR_COLS: &str = avatar_cols!();

const IN_CITY_SQL: &str = concat!(
    "select ",
    avatar_cols!(),
    " from game.avatars where city_id = $1 order by account_id"
);

macro_rules! avatar_update {
    ($tx:expr, $sql:literal, $($bind:expr),* $(,)?) => {{
        let sql = concat!($sql, " returning ", avatar_cols!());
        crate::encode::query_as::<Avatar>(sql)
            $(.bind($bind))*
            .fetch_optional($tx.as_executor())
            .await
            .map_err(map_sql)?
            .ok_or(DbError::NotFound)
    }};
}

/// One avatar.
///
/// Reads `game.avatars`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get(tx: &mut Tx<'_>, account: AccountId) -> Result<Option<Avatar>, DbError> {
    crate::encode::query_as::<Avatar>(&format!(
        "select {AVATAR_COLS} from game.avatars where account_id = $1"
    ))
    .bind(account)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// One avatar, locked `for update` so a second request for the same account
/// waits until this transaction ends.
///
/// Reads `game.avatars`. Locks the avatar row.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get_for_update(
    tx: &mut Tx<'_>,
    account: AccountId,
) -> Result<Option<Avatar>, DbError> {
    crate::encode::query_as::<Avatar>(&format!(
        "select {AVATAR_COLS} from game.avatars where account_id = $1 for update"
    ))
    .bind(account)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Inserts an avatar.
///
/// Writes `game.avatars`. Does not lock an existing row.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when the account already has an avatar or
/// does not exist.
pub async fn insert(tx: &mut Tx<'_>, avatar: &NewAvatar) -> Result<Avatar, DbError> {
    crate::encode::query_as::<Avatar>(&format!(
        "insert into game.avatars
            (account_id, city_id, lon, lat, housing, profession, needs, hobbies, daily_budget,
             workplace_poi_id)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         returning {AVATAR_COLS}"
    ))
    .bind(avatar.account_id)
    .bind(avatar.city_id)
    .bind(avatar.lon)
    .bind(avatar.lat)
    .bind(avatar.housing)
    .bind(&avatar.profession)
    .bind(Json(avatar.needs))
    .bind(avatar.hobbies.as_slice())
    .bind(avatar.daily_budget)
    .bind(avatar.workplace_poi_id.as_ref())
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Deletes the avatar. The account row stays.
///
/// Writes `game.avatars`. Locks the avatar row for the delete.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no avatar.
pub async fn delete(tx: &mut Tx<'_>, account: AccountId) -> Result<(), DbError> {
    touched(
        crate::encode::query("delete from game.avatars where account_id = $1")
            .bind(account)
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?,
    )
}

/// Sets longitude, latitude, and city.
///
/// Writes `game.avatars`. Locks the avatar row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no avatar.
pub async fn update_location(
    tx: &mut Tx<'_>,
    account: AccountId,
    city_id: CityId,
    lon: f64,
    lat: f64,
) -> Result<Avatar, DbError> {
    avatar_update!(
        tx,
        "update game.avatars set city_id = $2, lon = $3, lat = $4 where account_id = $1",
        account,
        city_id,
        lon,
        lat
    )
}

/// Sets `needs`.
///
/// Writes `game.avatars`. Locks the avatar row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no avatar.
pub async fn update_needs(
    tx: &mut Tx<'_>,
    account: AccountId,
    needs: &Needs,
) -> Result<Avatar, DbError> {
    avatar_update!(
        tx,
        "update game.avatars set needs = $2 where account_id = $1",
        account,
        Json(*needs)
    )
}

/// Sets `needs` for many avatars in one statement.
///
/// Writes `game.avatars` using `UNNEST`. Locks each matched avatar row.
/// Unknown accounts are skipped. An empty slice writes nothing.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("json")` when a needs value cannot be
/// encoded, and [`DbError::Sql`] on a write failure.
pub async fn update_needs_batch(
    tx: &mut Tx<'_>,
    rows: &[(AccountId, Needs)],
) -> Result<u64, DbError> {
    if rows.is_empty() {
        return Ok(0);
    }
    let ids: Vec<Uuid> = rows.iter().map(|(id, _)| id.as_uuid()).collect();
    let mut needs = Vec::with_capacity(rows.len());
    for (_, row) in rows {
        needs.push(to_json(row)?);
    }
    let result = crate::encode::query(
        "update game.avatars as a
         set needs = v.needs
         from unnest($1::uuid[], $2::jsonb[]) as v(account_id, needs)
         where a.account_id = v.account_id",
    )
    .bind(&ids)
    .bind(&needs)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(result.rows_affected())
}

/// Sets housing and the home plot. `at` also moves the avatar there; `None`
/// leaves its position alone.
///
/// Writes `game.avatars`. Locks the avatar row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no avatar.
pub async fn update_housing(
    tx: &mut Tx<'_>,
    account: AccountId,
    housing: Housing,
    home_plot_id: Option<&PlotId>,
    at: Option<(f64, f64)>,
) -> Result<Avatar, DbError> {
    let (lon, lat) = at.unzip();
    avatar_update!(
        tx,
        "update game.avatars
         set housing = $2, home_plot_id = $3, lon = coalesce($4, lon), lat = coalesce($5, lat)
         where account_id = $1",
        account,
        housing,
        home_plot_id,
        lon,
        lat
    )
}

/// Sets profession, seniority, hours worked, and training.
///
/// Writes `game.avatars`. Locks the avatar row. `training` `None` stores SQL null.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no avatar.
pub async fn update_profession(
    tx: &mut Tx<'_>,
    account: AccountId,
    profession: &str,
    seniority: Seniority,
    hours_worked: i32,
    training: Option<&Training>,
) -> Result<Avatar, DbError> {
    let training = opt_json(training)?;
    avatar_update!(
        tx,
        "update game.avatars set profession = $2, seniority = $3, hours_worked = $4, training = $5 where account_id = $1",
        account,
        profession,
        seniority,
        hours_worked,
        training
    )
}

/// Sets the NPC workplace, the player workplace, and the wage override.
///
/// Writes `game.avatars`. Locks the avatar row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no avatar.
pub async fn update_workplace(
    tx: &mut Tx<'_>,
    account: AccountId,
    workplace_poi_id: Option<&PoiId>,
    workplace_business_id: Option<BusinessId>,
    wage_override: Option<Coins>,
) -> Result<Avatar, DbError> {
    avatar_update!(
        tx,
        "update game.avatars set workplace_poi_id = $2, workplace_business_id = $3, wage_override = $4 where account_id = $1",
        account,
        workplace_poi_id,
        workplace_business_id,
        wage_override
    )
}

/// Sets the current routine step. `None` stores `{}`.
///
/// Writes `game.avatars`. Locks the avatar row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no avatar.
pub async fn update_activity(
    tx: &mut Tx<'_>,
    account: AccountId,
    activity: Option<&Activity>,
) -> Result<Avatar, DbError> {
    let activity = match activity {
        None => Value::Object(serde_json::Map::new()),
        Some(activity) => to_json(activity)?,
    };
    avatar_update!(
        tx,
        "update game.avatars set activity = $2 where account_id = $1",
        account,
        activity
    )
}

/// Sets the in-progress trip. `None` stores SQL null.
///
/// Writes `game.avatars`. Locks the avatar row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no avatar.
pub async fn update_travel(
    tx: &mut Tx<'_>,
    account: AccountId,
    travel: Option<&TravelState>,
) -> Result<Avatar, DbError> {
    let travel = opt_json(travel)?;
    avatar_update!(
        tx,
        "update game.avatars set travel = $2 where account_id = $1",
        account,
        travel
    )
}

/// Sets trait weights.
///
/// Writes `game.avatars`. Locks the avatar row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no avatar.
pub async fn update_traits(
    tx: &mut Tx<'_>,
    account: AccountId,
    traits: &Traits,
) -> Result<Avatar, DbError> {
    avatar_update!(
        tx,
        "update game.avatars set traits = $2 where account_id = $1",
        account,
        Json(traits)
    )
}

/// Replaces the hobby list.
///
/// Writes `game.avatars`. Locks the avatar row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no avatar, and
/// [`DbError::Constraint`] when a hobby is not allowed.
pub async fn update_hobbies(
    tx: &mut Tx<'_>,
    account: AccountId,
    hobbies: &[Hobby],
) -> Result<Avatar, DbError> {
    avatar_update!(
        tx,
        "update game.avatars set hobbies = $2 where account_id = $1",
        account,
        hobbies
    )
}

/// Sets `daily_budget`.
///
/// Writes `game.avatars`. Locks the avatar row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no avatar.
pub async fn update_budget(
    tx: &mut Tx<'_>,
    account: AccountId,
    daily_budget: Coins,
) -> Result<Avatar, DbError> {
    avatar_update!(
        tx,
        "update game.avatars set daily_budget = $2 where account_id = $1",
        account,
        daily_budget
    )
}

/// Sets `spent_day` and `spent_today` together.
///
/// Writes `game.avatars`. Locks the avatar row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no avatar.
pub async fn set_spent_today(
    tx: &mut Tx<'_>,
    account: AccountId,
    spent_day: NaiveDate,
    spent_today: Coins,
) -> Result<Avatar, DbError> {
    avatar_update!(
        tx,
        "update game.avatars set spent_day = $2, spent_today = $3 where account_id = $1",
        account,
        spent_day,
        spent_today
    )
}

/// Sets `nudges_today`.
///
/// Writes `game.avatars`. Locks the avatar row. Does not change `spent_day`.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no avatar.
pub async fn set_nudges_today(
    tx: &mut Tx<'_>,
    account: AccountId,
    nudges_today: i16,
) -> Result<Avatar, DbError> {
    avatar_update!(
        tx,
        "update game.avatars set nudges_today = $2 where account_id = $1",
        account,
        nudges_today
    )
}

/// Zeroes daily counters on avatars whose `spent_day` is not `local_date`.
///
/// Writes `game.avatars`. Locks the rows it changes. This is global: cities
/// on another local date are reset too. Prefer [`reset_daily_in_city`] from
/// a per-city tick.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn reset_daily_if_new_day(
    tx: &mut Tx<'_>,
    local_date: NaiveDate,
) -> Result<u64, DbError> {
    let result = crate::encode::query(
        "update game.avatars
         set spent_today = 0, nudges_today = 0, spent_day = $1
         where spent_day is distinct from $1",
    )
    .bind(local_date)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(result.rows_affected())
}

/// Zeroes daily counters for one city when `spent_day` is not `local_date`.
///
/// Writes `game.avatars`. Locks the rows it changes.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn reset_daily_in_city(
    tx: &mut Tx<'_>,
    city_id: CityId,
    local_date: NaiveDate,
) -> Result<u64, DbError> {
    let result = crate::encode::query(
        "update game.avatars
         set spent_today = 0, nudges_today = 0, spent_day = $2
         where city_id = $1 and spent_day is distinct from $2",
    )
    .bind(city_id)
    .bind(local_date)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(result.rows_affected())
}

/// Avatars in a city, as a stream. The stream borrows `tx`.
///
/// Reads `game.avatars`. Does not lock. Consume the stream before the next
/// query on the same transaction.
///
/// # Errors
///
/// Each item is [`DbError::Sql`] when that row cannot be read.
pub fn in_city<'a>(tx: &'a mut Tx<'_>, city_id: CityId) -> BoxStream<'a, Result<Avatar, DbError>> {
    crate::encode::query_as::<Avatar>(IN_CITY_SQL)
        .bind(city_id)
        .fetch(tx.as_executor())
        .map_err(map_sql)
        .boxed()
}

/// Counts avatars by housing.
///
/// Reads `game.avatars`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn count_by_housing(tx: &mut Tx<'_>) -> Result<Vec<HousingCount>, DbError> {
    crate::encode::query_as(
        "select housing, count(*)::bigint as count
         from game.avatars
         group by housing
         order by housing",
    )
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

fn to_json<T: Serialize>(value: &T) -> Result<Value, DbError> {
    serde_json::to_value(value).map_err(|_| DbError::Constraint("json".to_owned()))
}

/// `None` binds SQL NULL, never the jsonb value `'null'`: the columns use
/// SQL NULL for "no trip" and "no training", and every comparison relies on it.
fn opt_json<T: Serialize>(value: Option<&T>) -> Result<Option<Value>, DbError> {
    value.map(to_json).transpose()
}

#[allow(clippy::needless_pass_by_value, reason = "used as a `map` callback")]
fn touched(result: sqlx::postgres::PgQueryResult) -> Result<(), DbError> {
    if result.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}
