//! Familiarity, stamps, friendships, diary facts, and daily choices.
//!
//! Visit and meet thresholds come from config. This module only counts and
//! stores the level the caller's thresholds imply.

use crate::Tx;
use crate::encode::row;
use crate::error::{DbError, map_sql};
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde_json::Value;
use terra_core::domain::{AccountId, CityId, DailySlot};

/// One `game.place_familiarity` row.
#[derive(Debug, Clone)]
pub struct PlaceFamiliarity {
    /// Column `account_id`.
    pub account_id: AccountId,
    /// Column `place_id`. A POI id or a business id.
    pub place_id: String,
    /// Column `visits`.
    pub visits: i32,
    /// Column `level`. `0` new, `1` known, `2` regular, `3` favourite.
    pub level: i16,
    /// Column `last_visit`.
    pub last_visit: Option<DateTime<Utc>>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(PlaceFamiliarity {
    account_id,
    place_id,
    visits,
    level,
    last_visit,
    created_at
});

/// One `game.stamps` row.
#[derive(Debug, Clone)]
pub struct Stamp {
    /// Column `account_id`.
    pub account_id: AccountId,
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `stamp`.
    pub stamp: String,
    /// Column `at`.
    pub at: DateTime<Utc>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(Stamp {
    account_id,
    city_id,
    stamp,
    at,
    created_at
});

/// One `game.friendships` row. `a` is less than `b`.
#[derive(Debug, Clone)]
pub struct Friendship {
    /// Column `a`.
    pub a: AccountId,
    /// Column `b`.
    pub b: AccountId,
    /// Column `meets`.
    pub meets: i32,
    /// Column `level`.
    pub level: i16,
    /// Column `last_meet`.
    pub last_meet: Option<DateTime<Utc>>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(Friendship {
    a,
    b,
    meets,
    level,
    last_meet,
    created_at
});

/// One `game.diary_facts` row.
#[derive(Debug, Clone)]
pub struct DiaryFact {
    /// Column `account_id`.
    pub account_id: AccountId,
    /// Column `day`.
    pub day: NaiveDate,
    /// Column `seq`.
    pub seq: i16,
    /// Column `fact`.
    pub fact: Value,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(DiaryFact {
    account_id,
    day,
    seq,
    fact,
    created_at
});

/// One `game.daily_choices` row.
#[derive(Debug, Clone)]
pub struct DailyChoice {
    /// Column `account_id`.
    pub account_id: AccountId,
    /// Column `day`.
    pub day: NaiveDate,
    /// Column `slot`.
    pub slot: DailySlot,
    /// Column `options`.
    pub options: Value,
    /// Column `chosen`.
    pub chosen: Option<String>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(DailyChoice {
    account_id,
    day,
    slot,
    options,
    chosen,
    created_at
});

/// How a visit or a meeting moved a level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelChange {
    /// Level before this event. Zero when the row is new.
    pub before: i16,
    /// Level after applying the thresholds.
    pub after: i16,
    /// Visits or meetings after the increment.
    pub count: i32,
}

/// Records a visit and returns how the level moved.
///
/// Writes `game.place_familiarity`. Locks the familiarity row.
/// `thresholds` are the visit counts for levels 1, 2, and 3, in order.
/// `place_id` is a POI id or a business id.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn record_visit(
    tx: &mut Tx<'_>,
    account: AccountId,
    place_id: &str,
    at: DateTime<Utc>,
    thresholds: &[i32],
) -> Result<LevelChange, DbError> {
    let previous: Option<i16> = crate::encode::query_scalar(
        "select level from game.place_familiarity
         where account_id = $1 and place_id = $2
         for update",
    )
    .bind(account)
    .bind(place_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let visits: i32 = crate::encode::query_scalar(
        "insert into game.place_familiarity (account_id, place_id, visits, level, last_visit)
         values ($1, $2, 1, 0, $3)
         on conflict (account_id, place_id) do update
           set visits = game.place_familiarity.visits + 1, last_visit = excluded.last_visit
         returning visits",
    )
    .bind(account)
    .bind(place_id)
    .bind(at)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let after = level_from_thresholds(visits, thresholds);
    crate::encode::query(
        "update game.place_familiarity set level = $3
         where account_id = $1 and place_id = $2",
    )
    .bind(account)
    .bind(place_id)
    .bind(after)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(LevelChange {
        before: previous.unwrap_or(0),
        after,
        count: visits,
    })
}

/// Inserts a stamp when the avatar does not already have it.
///
/// Writes `game.stamps`. Does not lock an existing row (`do nothing`).
/// Returns whether this call inserted the row.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn insert_stamp(
    tx: &mut Tx<'_>,
    account: AccountId,
    city_id: CityId,
    stamp: &str,
) -> Result<bool, DbError> {
    let inserted: Option<i32> = crate::encode::query_scalar(
        "insert into game.stamps (account_id, city_id, stamp)
         values ($1, $2, $3)
         on conflict (account_id, city_id, stamp) do nothing
         returning 1",
    )
    .bind(account)
    .bind(city_id)
    .bind(stamp)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(inserted.is_some())
}

/// Records a meeting. The pair is stored with the smaller id first.
///
/// Writes `game.friendships`. Locks the friendship row.
/// `thresholds` are the meet counts for levels 1, 2, … in order.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("friendships_order")` when both ids are equal.
pub async fn record_meet(
    tx: &mut Tx<'_>,
    first: AccountId,
    second: AccountId,
    at: DateTime<Utc>,
    thresholds: &[i32],
) -> Result<LevelChange, DbError> {
    if first == second {
        return Err(DbError::Constraint("friendships_order".to_owned()));
    }
    let (a, b) = ordered(first, second);
    let previous: Option<i16> = crate::encode::query_scalar(
        "select level from game.friendships where a = $1 and b = $2 for update",
    )
    .bind(a)
    .bind(b)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let meets: i32 = crate::encode::query_scalar(
        "insert into game.friendships (a, b, meets, level, last_meet)
         values ($1, $2, 1, 0, $3)
         on conflict (a, b) do update
           set meets = game.friendships.meets + 1, last_meet = excluded.last_meet
         returning meets",
    )
    .bind(a)
    .bind(b)
    .bind(at)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let after = level_from_thresholds(meets, thresholds);
    crate::encode::query("update game.friendships set level = $3 where a = $1 and b = $2")
        .bind(a)
        .bind(b)
        .bind(after)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    Ok(LevelChange {
        before: previous.unwrap_or(0),
        after,
        count: meets,
    })
}

/// Appends facts for one local day. Sequence numbers continue after the last one.
///
/// Writes `game.diary_facts`. Takes a transaction advisory lock for the
/// account and day so two appends cannot take the same `seq`.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn append_facts(
    tx: &mut Tx<'_>,
    account: AccountId,
    day: NaiveDate,
    facts: &[Value],
) -> Result<(), DbError> {
    if facts.is_empty() {
        return Ok(());
    }
    let lock_key = i64::from(day.year()) * 512 + i64::from(day.ordinal());
    crate::encode::query("select pg_advisory_xact_lock(hashtextextended($1::text, $2))")
        .bind(account.as_uuid())
        .bind(lock_key)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    crate::encode::query(
        "insert into game.diary_facts (account_id, day, seq, fact)
         select $1, $2, (base.n + u.ord)::smallint, u.fact
         from (select coalesce(max(seq), 0) as n
               from game.diary_facts
               where account_id = $1 and day = $2) as base,
              unnest($3::jsonb[]) with ordinality as u(fact, ord)",
    )
    .bind(account)
    .bind(day)
    .bind(facts)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// Facts from the `days` most recent local dates that have any.
///
/// Reads `game.diary_facts`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("days")` when `days` is negative.
pub async fn read_days(
    tx: &mut Tx<'_>,
    account: AccountId,
    days: i32,
) -> Result<Vec<DiaryFact>, DbError> {
    if days < 0 {
        return Err(DbError::Constraint("days".to_owned()));
    }
    crate::encode::query_as(
        "select account_id, day, seq, fact, created_at
         from game.diary_facts
         where account_id = $1
           and day in (
               select distinct day from game.diary_facts
               where account_id = $1
               order by day desc
               limit $2
           )
         order by day desc, seq",
    )
    .bind(account)
    .bind(days)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Returns today's options, inserting `options` only when the row is new.
///
/// Writes `game.daily_choices` when the slot is missing. An existing row is
/// not overwritten and is not locked (`do nothing`).
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn get_or_create_choice(
    tx: &mut Tx<'_>,
    account: AccountId,
    day: NaiveDate,
    slot: DailySlot,
    options: &Value,
) -> Result<DailyChoice, DbError> {
    let inserted: Option<DailyChoice> = crate::encode::query_as(
        "insert into game.daily_choices (account_id, day, slot, options)
         values ($1, $2, $3, $4)
         on conflict (account_id, day, slot) do nothing
         returning account_id, day, slot, options, chosen, created_at",
    )
    .bind(account)
    .bind(day)
    .bind(slot)
    .bind(options)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if let Some(row) = inserted {
        return Ok(row);
    }
    let row = crate::encode::query_as(
        "select account_id, day, slot, options, chosen, created_at
         from game.daily_choices
         where account_id = $1 and day = $2 and slot = $3",
    )
    .bind(account)
    .bind(day)
    .bind(slot)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    row.ok_or(DbError::NotFound)
}

/// Records the chosen option id.
///
/// Writes `game.daily_choices`. Locks the choice row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the slot was not created.
pub async fn choose(
    tx: &mut Tx<'_>,
    account: AccountId,
    day: NaiveDate,
    slot: DailySlot,
    chosen: &str,
) -> Result<(), DbError> {
    let result = crate::encode::query(
        "update game.daily_choices set chosen = $4
         where account_id = $1 and day = $2 and slot = $3",
    )
    .bind(account)
    .bind(day)
    .bind(slot)
    .bind(chosen)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if result.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

fn level_from_thresholds(count: i32, thresholds: &[i32]) -> i16 {
    let reached = thresholds.iter().filter(|step| count >= **step).count();
    i16::try_from(reached).unwrap_or(i16::MAX)
}

fn ordered(first: AccountId, second: AccountId) -> (AccountId, AccountId) {
    if first.as_uuid() < second.as_uuid() {
        (first, second)
    } else {
        (second, first)
    }
}
