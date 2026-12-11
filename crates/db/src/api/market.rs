//! Market statements with no counterpart in the shared modules.
//!
//! Holdings, listings, auctions, rentals, mortgages and the registry are read
//! and written through [`crate::holdings`], [`crate::market`],
//! [`crate::rentals`], [`crate::bank`] and [`crate::registry`]. Money and the
//! plot lifecycle go through [`crate::ledger`] and [`crate::lifecycle`].

use uuid::Uuid;

use crate::error::map_sql as map_db;
use crate::{DbError, Tx};

/// Longitude and latitude of a POI, or of a building when `id` is a plot id.
pub async fn poi_lonlat(tx: &mut Tx<'_>, id: &str) -> Result<Option<(f64, f64)>, DbError> {
    let poi: Option<(f64, f64)> = sqlx::query_as(
        "SELECT ST_X(geom)::float8, ST_Y(geom)::float8 FROM registry.pois WHERE poi_id = $1",
    )
    .bind(id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_db)?;
    if poi.is_some() {
        return Ok(poi);
    }
    sqlx::query_as(
        "SELECT ST_X(centroid)::float8, ST_Y(centroid)::float8
         FROM registry.buildings WHERE plot_id = $1",
    )
    .bind(id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_db)
}

/// True when a ledger transaction already used `idem`.
pub async fn ledger_key_used(tx: &mut Tx<'_>, idem: Uuid) -> Result<bool, DbError> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game.ledger_tx WHERE idem_key = $1)")
        .bind(idem)
        .fetch_one(tx.as_executor())
        .await
        .map_err(map_db)
}

/// Sets what the buyer paid, after a transfer. Returns rows written.
pub async fn set_acquired_price(tx: &mut Tx<'_>, plot: &str, price: i64) -> Result<u64, DbError> {
    let done = sqlx::query("UPDATE game.holdings SET acquired_price = $2 WHERE plot_id = $1")
        .bind(plot)
        .bind(price)
        .execute(tx.as_executor())
        .await
        .map_err(map_db)?;
    Ok(done.rows_affected())
}

/// Deletes a vacant, listed unit. Returns rows deleted.
pub async fn delete_listed_rental(tx: &mut Tx<'_>, id: Uuid) -> Result<u64, DbError> {
    let done = sqlx::query(
        "DELETE FROM game.rentals WHERE rental_id = $1 AND status = 'listed' AND tenant IS NULL",
    )
    .bind(id)
    .execute(tx.as_executor())
    .await
    .map_err(map_db)?;
    Ok(done.rows_affected())
}

/// Sum of the account's bids in open auctions. Escrow above this sum is free
/// to release.
///
/// Reads without locking the bid rows. A caller that releases escrow must lock
/// the `escrow:` balance row first ([`crate::ledger::lock_balances`]): a bid
/// posts its escrow before it inserts the bid row, so after that lock every
/// bid that is not in this sum cannot have escrow left to take, and a bid that
/// is waits for the lock. (Locking the bid rows here would invert the tick's
/// bid-row-then-balance order.)
pub async fn open_bid_total(tx: &mut Tx<'_>, account: Uuid) -> Result<i64, DbError> {
    let amounts: Vec<i64> = sqlx::query_scalar(
        "SELECT b.amount FROM game.bids AS b
         JOIN game.auctions AS a ON a.auction_id = b.auction_id
         WHERE b.bidder = $1 AND a.status = 'open'",
    )
    .bind(account)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_db)?;
    Ok(amounts.iter().sum())
}
