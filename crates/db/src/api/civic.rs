//! Civic reads the api needs that [`crate::civic`] and [`crate::registry`]
//! do not cover.

use uuid::Uuid;

use crate::error::map_sql as map_db;
use crate::{DbError, Tx};

/// IANA time zone of a registry city. Cheaper than [`crate::registry::city`],
/// which also computes the area.
///
/// Reads `registry.cities`.
///
/// # Errors
///
/// Returns [`DbError`] on a read failure.
pub async fn city_tz(tx: &mut Tx<'_>, city: i64) -> Result<Option<String>, DbError> {
    sqlx::query_scalar("SELECT tz FROM registry.cities WHERE city_id = $1")
        .bind(city)
        .fetch_optional(tx.as_executor())
        .await
        .map_err(map_db)
}

/// Whether `account` is a candidate in `election`.
///
/// Reads `game.candidates`.
///
/// # Errors
///
/// Returns [`DbError`] on a read failure.
pub async fn is_candidate(tx: &mut Tx<'_>, election: Uuid, account: Uuid) -> Result<bool, DbError> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game.candidates
                        WHERE election_id = $1 AND account_id = $2)",
    )
    .bind(election)
    .bind(account)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_db)
}
