//! Fixtures for tests of crates that cannot hold SQL themselves.
//!
//! Each helper writes straight to the tables, bypassing the game rules, so a
//! test can set up or inspect a state the public API cannot reach. Never call
//! these outside tests, and never on the real database.

use chrono::Utc;
use uuid::Uuid;

use crate::error::map_sql;
use crate::{Db, DbError};

/// Inserts a homeless avatar in the city of `plot` and marks the account
/// onboarded.
///
/// # Errors
///
/// [`DbError`] when the plot or account is missing.
pub async fn seed_avatar(db: &Db, account: Uuid, plot: &str) -> Result<(), DbError> {
    let done = sqlx::query(
        "INSERT INTO game.avatars (
            account_id, city_id, lon, lat, housing, profession, seniority,
            needs, traits, hobbies, daily_budget, activity
         ) SELECT $1, city_id, 19.0408, 47.4979, 'homeless', 'barista', 'junior',
            '{\"food\":80,\"rest\":80,\"fun\":80}'::jsonb, '{}'::jsonb, '{}', 100000, '{}'::jsonb
           FROM registry.buildings WHERE plot_id = $2",
    )
    .bind(account)
    .bind(plot)
    .execute(db.pool())
    .await
    .map_err(map_sql)?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    sqlx::query("UPDATE game.accounts SET onboarded = true WHERE account_id = $1")
        .bind(account)
        .execute(db.pool())
        .await
        .map_err(map_sql)?;
    Ok(())
}

/// Frees `plot` of everything a test attached to it. Errors are ignored.
pub async fn clear_plot(db: &Db, plot: &str) {
    for sql in [
        "DELETE FROM game.bids WHERE auction_id IN (SELECT auction_id FROM game.auctions WHERE plot_id = $1)",
        "DELETE FROM game.auctions WHERE plot_id = $1",
        "DELETE FROM game.market_listings WHERE plot_id = $1",
        "DELETE FROM game.mortgages WHERE plot_id = $1",
        "DELETE FROM game.rentals WHERE plot_id = $1",
        "DELETE FROM game.businesses WHERE plot_id = $1",
        "UPDATE game.avatars SET home_plot_id = NULL WHERE home_plot_id = $1",
        "DELETE FROM game.holdings WHERE plot_id = $1",
    ] {
        let _ = sqlx::query(sql).bind(plot).execute(db.pool()).await;
    }
}

/// Active mortgages on a plot.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn active_mortgages(db: &Db, plot: &str) -> Result<i64, DbError> {
    sqlx::query_scalar(
        "SELECT count(*) FROM game.mortgages WHERE plot_id = $1 AND status = 'active'",
    )
    .bind(plot)
    .fetch_one(db.pool())
    .await
    .map_err(map_sql)
}

/// Listings on a plot.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn listings(db: &Db, plot: &str) -> Result<i64, DbError> {
    sqlx::query_scalar("SELECT count(*) FROM game.market_listings WHERE plot_id = $1")
        .bind(plot)
        .fetch_one(db.pool())
        .await
        .map_err(map_sql)
}

/// Owner of a plot, when it has a holding.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn owner_of(db: &Db, plot: &str) -> Result<Option<Uuid>, DbError> {
    let owner: Option<Option<Uuid>> =
        sqlx::query_scalar("SELECT owner FROM game.holdings WHERE plot_id = $1")
            .bind(plot)
            .fetch_optional(db.pool())
            .await
            .map_err(map_sql)?;
    Ok(owner.flatten())
}

/// Home plot of an avatar.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn home_plot(db: &Db, account: Uuid) -> Result<Option<String>, DbError> {
    let home: Option<Option<String>> =
        sqlx::query_scalar("SELECT home_plot_id FROM game.avatars WHERE account_id = $1")
            .bind(account)
            .fetch_optional(db.pool())
            .await
            .map_err(map_sql)?;
    Ok(home.flatten())
}

/// Freezes or unfreezes a holding.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn set_frozen(db: &Db, plot: &str, frozen: bool) -> Result<(), DbError> {
    sqlx::query("UPDATE game.holdings SET frozen = $2 WHERE plot_id = $1")
        .bind(plot)
        .bind(frozen)
        .execute(db.pool())
        .await
        .map_err(map_sql)?;
    Ok(())
}

/// Opens a city auction on `plot` running from an hour ago to tomorrow.
///
/// # Errors
///
/// [`DbError`] when the plot is missing or already has an open auction.
pub async fn open_auction(db: &Db, auction: Uuid, plot: &str, min_bid: i64) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO game.auctions (auction_id, plot_id, city_id, kind, min_bid, starts_at, ends_at, status)
         SELECT $1, $2, city_id, 'city_auction', $3, now() - interval '1 hour', now() + interval '1 day', 'open'
         FROM registry.buildings WHERE plot_id = $2",
    )
    .bind(auction)
    .bind(plot)
    .bind(min_bid)
    .execute(db.pool())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// Notifications of one kind an account received.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn notifications(db: &Db, account: Uuid, kind: &str) -> Result<i64, DbError> {
    sqlx::query_scalar(
        "SELECT count(*) FROM game.notifications WHERE account_id = $1 AND kind = $2",
    )
    .bind(account)
    .bind(kind)
    .fetch_one(db.pool())
    .await
    .map_err(map_sql)
}

/// Rows in `game.idempotency` for an account.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn idempotency_rows(db: &Db, account: Uuid) -> Result<i64, DbError> {
    sqlx::query_scalar("SELECT count(*) FROM game.idempotency WHERE account_id = $1")
        .bind(account)
        .fetch_one(db.pool())
        .await
        .map_err(map_sql)
}

/// Removes the avatar of a test account. Errors are ignored.
pub async fn cleanup_avatar(db: &Db, account: Uuid) {
    let _ = sqlx::query("DELETE FROM game.avatars WHERE account_id = $1")
        .bind(account)
        .execute(db.pool())
        .await;
}

/// The game time now, for tests that compare with `now()`.
#[must_use]
pub fn now() -> chrono::DateTime<Utc> {
    Utc::now()
}
