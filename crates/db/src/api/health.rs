//! Liveness probes.

use crate::error::map_sql;
use crate::{Db, DbError};

/// `SELECT 1`.
///
/// # Errors
///
/// [`DbError::Sql`] when the database does not answer.
pub async fn ping(db: &Db) -> Result<(), DbError> {
    let _: i32 = sqlx::query_scalar("SELECT 1")
        .fetch_one(db.pool())
        .await
        .map_err(map_sql)?;
    Ok(())
}

/// True when the game schema and `post_tx` are present.
///
/// # Errors
///
/// [`DbError::Sql`] when the probe query itself fails.
pub async fn schema_ready(db: &Db) -> Result<bool, DbError> {
    let accounts: Option<String> = sqlx::query_scalar("SELECT to_regclass('game.accounts')::text")
        .fetch_one(db.pool())
        .await
        .map_err(map_sql)?;
    if accounts.is_none() {
        return Ok(false);
    }
    let posted: bool = sqlx::query_scalar(
        "SELECT to_regprocedure('game.post_tx(text,uuid,timestamptz,bigint,text,jsonb,text[],bigint[])') IS NOT NULL",
    )
    .fetch_one(db.pool())
    .await
    .map_err(map_sql)?;
    Ok(posted)
}
