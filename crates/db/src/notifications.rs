//! Player notifications. Rows older than seven days are deleted by [`crate::ops::purge_old`].

use crate::encode::row;
use chrono::{DateTime, Utc};
use serde_json::Value;
use terra_core::domain::AccountId;
use uuid::Uuid;

use crate::Tx;
use crate::error::{DbError, map_sql};

/// One `game.notifications` row.
#[derive(Debug, Clone)]
pub struct Notification {
    /// Column `id`.
    pub id: Uuid,
    /// Column `account_id`.
    pub account_id: AccountId,
    /// Column `kind`.
    pub kind: String,
    /// Column `payload`.
    pub payload: Value,
    /// Column `read_at`.
    pub read_at: Option<DateTime<Utc>>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(Notification {
    id,
    account_id,
    kind,
    payload,
    read_at,
    created_at
});

/// Inserts a notification and returns its id.
///
/// Writes `game.notifications`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when the account does not exist.
pub async fn create(
    tx: &mut Tx<'_>,
    account: AccountId,
    kind: &str,
    payload: &Value,
) -> Result<Uuid, DbError> {
    let id = Uuid::now_v7();
    crate::encode::query(
        "insert into game.notifications (id, account_id, kind, payload) values ($1, $2, $3, $4)",
    )
    .bind(id)
    .bind(account)
    .bind(kind)
    .bind(payload)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(id)
}

/// Up to `limit` notifications for an account, oldest first. `since` is
/// exclusive on `created_at`.
///
/// Reads `game.notifications`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("limit")` when `limit` is negative, and
/// [`DbError::Sql`] on a read failure.
pub async fn list(
    tx: &mut Tx<'_>,
    account: AccountId,
    since: Option<DateTime<Utc>>,
    limit: i64,
) -> Result<Vec<Notification>, DbError> {
    let limit = crate::error::nonneg_limit(limit)?;
    crate::encode::query_as(
        "select id, account_id, kind, payload, read_at, created_at
         from game.notifications
         where account_id = $1
           and ($2::timestamptz is null or created_at > $2)
         order by created_at, id
         limit $3",
    )
    .bind(account)
    .bind(since)
    .bind(limit)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Sets `read_at`.
///
/// Writes `game.notifications`. Locks the notification row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the id is unknown.
pub async fn mark_read(tx: &mut Tx<'_>, id: Uuid, at: DateTime<Utc>) -> Result<(), DbError> {
    let result = crate::encode::query("update game.notifications set read_at = $2 where id = $1")
        .bind(id)
        .bind(at)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    if result.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

/// Marks the account's own unread notifications in `ids` as read at `at`.
/// Ids that are unknown, already read, or another account's are skipped.
///
/// Writes `game.notifications`. Locks the matching rows.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn mark_many_read(
    tx: &mut Tx<'_>,
    account: AccountId,
    ids: &[Uuid],
    at: DateTime<Utc>,
) -> Result<(), DbError> {
    crate::encode::query(
        "update game.notifications
         set read_at = $3
         where account_id = $1 and id = any($2) and read_at is null",
    )
    .bind(account)
    .bind(ids)
    .bind(at)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}
