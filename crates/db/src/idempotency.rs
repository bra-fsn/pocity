//! Stored responses for the `Idempotency-Key` header.

use crate::encode::row;
use serde_json::Value;
use terra_core::domain::AccountId;
use uuid::Uuid;

use crate::Tx;
use crate::error::{DbError, map_sql};

/// One `game.idempotency` row.
#[derive(Debug, Clone)]
pub struct Idempotency {
    /// Column `key`.
    pub key: Uuid,
    /// Column `account_id`.
    pub account_id: AccountId,
    /// Column `endpoint`.
    pub endpoint: String,
    /// Column `status`, an HTTP status code.
    pub status: i16,
    /// Column `response`.
    pub response: Value,
    /// Column `created_at`.
    pub created_at: chrono::DateTime<chrono::Utc>,
}

row!(Idempotency {
    key,
    account_id,
    endpoint,
    status,
    response,
    created_at
});

/// The stored response for this account and key.
///
/// Reads `game.idempotency`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get(
    tx: &mut Tx<'_>,
    key: Uuid,
    account: AccountId,
) -> Result<Option<Idempotency>, DbError> {
    crate::encode::query_as(
        "select key, account_id, endpoint, status, response, created_at
         from game.idempotency
         where key = $1 and account_id = $2 and state = 'done'",
    )
    .bind(key)
    .bind(account)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// The stored response for this account, key and endpoint.
///
/// Like [`get`], but a key already stored for a different endpoint is an error
/// instead of the other endpoint's response. Use this on the request path.
///
/// Reads `game.idempotency`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("idempotency_endpoint")` when the key was
/// used on another endpoint (map it to HTTP 409), and [`DbError::Sql`] on a
/// read failure.
pub async fn check(
    tx: &mut Tx<'_>,
    key: Uuid,
    account: AccountId,
    endpoint: &str,
) -> Result<Option<Idempotency>, DbError> {
    match get(tx, key, account).await? {
        Some(row) if row.endpoint != endpoint => {
            Err(DbError::Constraint("idempotency_endpoint".to_owned()))
        }
        other => Ok(other),
    }
}

/// Stores a response. A repeat of the same key and endpoint keeps the first row.
///
/// Writes `game.idempotency`. The insert locks the new row. A conflicting key
/// owned by another account is [`DbError::Constraint`]`("idempotency")`; the
/// same account reusing it on another endpoint is
/// [`DbError::Constraint`]`("idempotency_endpoint")`.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when the key belongs to another account or
/// to another endpoint.
pub async fn put(
    tx: &mut Tx<'_>,
    key: Uuid,
    account: AccountId,
    endpoint: &str,
    status: i16,
    response: &Value,
) -> Result<Idempotency, DbError> {
    let inserted: Option<Idempotency> = crate::encode::query_as(
        "insert into game.idempotency (key, account_id, endpoint, status, response)
         values ($1, $2, $3, $4, $5)
         on conflict (account_id, key) do nothing
         returning key, account_id, endpoint, status, response, created_at",
    )
    .bind(key)
    .bind(account)
    .bind(endpoint)
    .bind(status)
    .bind(response)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if let Some(row) = inserted {
        return Ok(row);
    }
    let existing = crate::encode::query_as::<Idempotency>(
        "select key, account_id, endpoint, status, response, created_at
         from game.idempotency
         where key = $1 and account_id = $2",
    )
    .bind(key)
    .bind(account)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    match existing {
        Some(row) if row.endpoint == endpoint => Ok(row),
        Some(_) => Err(DbError::Constraint("idempotency_endpoint".to_owned())),
        None => Err(DbError::NotFound),
    }
}

/// `(endpoint, body_hash, state, status, response)` of a stored key.
type StoredKey = (String, Option<Vec<u8>>, String, i16, Value);

/// What [`begin`] found.
#[derive(Debug, Clone, PartialEq)]
pub enum Begin {
    /// The key is new (or its first attempt's owner is gone and this attempt
    /// took the claim over): run the request, then [`finish`] or [`abandon`].
    Started,
    /// The same request finished before: send the stored response.
    Replay {
        /// Stored HTTP status.
        status: i16,
        /// Stored body, `null` for none.
        response: Value,
    },
    /// The same request is still running elsewhere.
    InProgress,
    /// The key was used for another endpoint or another body.
    Mismatch,
}

/// The right to run one request attempt for `(account, key)`.
///
/// Holds a session-level advisory lock on a connection of its own for as long
/// as the attempt lives. The lock is what tells a running attempt from a dead
/// one: a `pending` claim whose lock can be taken has no owner any more (the
/// process crashed, or the connection dropped), so its claim may be taken
/// over, however recently it was made. A claim whose owner is alive is never
/// taken over, however long the request runs.
///
/// Call [`AttemptGuard::release`] when the attempt is over. A guard that is
/// dropped instead (a cancelled request) closes its connection, which
/// releases the lock too.
#[derive(Debug)]
pub struct AttemptGuard {
    conn: Option<sqlx::pool::PoolConnection<sqlx::Postgres>>,
    name: String,
    held: bool,
    token: Uuid,
}

impl AttemptGuard {
    /// True when this attempt owns the key.
    #[must_use]
    pub fn held(&self) -> bool {
        self.held
    }

    /// The token this attempt writes into the claim.
    #[must_use]
    pub fn token(&self) -> Uuid {
        self.token
    }

    /// Releases the advisory lock and returns the connection to the pool.
    pub async fn release(mut self) {
        let Some(mut conn) = self.conn.take() else {
            return;
        };
        if self.held {
            let unlocked = sqlx::query("select pg_advisory_unlock(hashtextextended($1, 0))")
                .bind(&self.name)
                .execute(&mut *conn)
                .await;
            if unlocked.is_err() {
                // Do not hand a connection that may still hold the lock back to the pool.
                drop(conn.detach());
            }
        }
    }
}

impl Drop for AttemptGuard {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            // Closing the session releases its advisory locks.
            drop(conn.detach());
        }
    }
}

impl crate::Db {
    /// Tries to become the owner of one request attempt for `(account, key)`.
    ///
    /// The returned guard reports [`AttemptGuard::held`]: false means another
    /// live attempt owns the key right now.
    ///
    /// # Errors
    ///
    /// [`DbError::Sql`] when no connection is available or the lock call fails.
    pub async fn attempt_lock(
        &self,
        account: AccountId,
        key: Uuid,
    ) -> Result<AttemptGuard, DbError> {
        let mut conn = self.pool().acquire().await.map_err(map_sql)?;
        let name = format!("idem:{}:{key}", account.as_uuid());
        let held: bool = sqlx::query_scalar("select pg_try_advisory_lock(hashtextextended($1, 0))")
            .bind(&name)
            .fetch_one(&mut *conn)
            .await
            .map_err(map_sql)?;
        Ok(AttemptGuard {
            conn: Some(conn),
            name,
            held,
            token: Uuid::now_v7(),
        })
    }
}

/// Claims `(account, key)` for one request attempt, in the caller's transaction.
///
/// `guard` is the attempt's [`AttemptGuard`]. Only a holder of the lock may
/// insert a `pending` row (`ON CONFLICT DO NOTHING`, so two racing requests
/// with the same key cannot both start), or take over a `pending` row it
/// finds: the lock proves the earlier attempt's owner is gone. An attempt that
/// does not hold the lock only reads: it gets the stored response of a
/// finished request, [`Begin::Mismatch`], or [`Begin::InProgress`].
///
/// Commit this transaction before running the request, so a concurrent request
/// sees the claim. The key is bound to `endpoint` and `body_hash`: a repeat
/// with another endpoint or hash is [`Begin::Mismatch`]. Rows without a hash
/// (from before the column existed) match any hash.
///
/// Writes `game.idempotency`; locks the row for the statement.
///
/// # Errors
///
/// [`DbError::Sql`] on a failure, [`DbError::Constraint`] when the account
/// does not exist.
pub async fn begin(
    tx: &mut Tx<'_>,
    key: Uuid,
    account: AccountId,
    endpoint: &str,
    body_hash: &[u8],
    guard: &AttemptGuard,
) -> Result<Begin, DbError> {
    if guard.held {
        let inserted: Option<Uuid> = sqlx::query_scalar(
            "insert into game.idempotency
                (key, account_id, endpoint, status, response, state, body_hash, attempt)
             values ($1, $2, $3, 0, 'null'::jsonb, 'pending', $4, $5)
             on conflict (account_id, key) do nothing
             returning key",
        )
        .bind(key)
        .bind(account.as_uuid())
        .bind(endpoint)
        .bind(body_hash)
        .bind(guard.token)
        .fetch_optional(tx.as_executor())
        .await
        .map_err(map_sql)?;
        if inserted.is_some() {
            return Ok(Begin::Started);
        }
    }
    let row: Option<StoredKey> = sqlx::query_as(
        "select endpoint, body_hash, state, status, response
         from game.idempotency where key = $1 and account_id = $2",
    )
    .bind(key)
    .bind(account.as_uuid())
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let Some((stored_endpoint, stored_hash, state, status, response)) = row else {
        // Purged between the statements, or the owner has not inserted yet.
        return Ok(Begin::InProgress);
    };
    if stored_endpoint != endpoint || stored_hash.is_some_and(|hash| hash != body_hash) {
        return Ok(Begin::Mismatch);
    }
    if state == "done" {
        return Ok(Begin::Replay { status, response });
    }
    if !guard.held {
        return Ok(Begin::InProgress);
    }
    // Pending, and we hold the lock: the attempt that made the claim is gone.
    let taken: Option<Uuid> = sqlx::query_scalar(
        "update game.idempotency set attempt = $3, created_at = now()
         where key = $1 and account_id = $2 and state = 'pending'
         returning key",
    )
    .bind(key)
    .bind(account.as_uuid())
    .bind(guard.token)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(if taken.is_some() {
        Begin::Started
    } else {
        Begin::InProgress
    })
}

/// Stores the response of a request claimed with [`begin`]. Only the attempt
/// that owns the claim (`attempt`) can finish it; false when it no longer does.
///
/// Writes `game.idempotency`.
///
/// # Errors
///
/// [`DbError::Sql`] on a failure.
pub async fn finish(
    tx: &mut Tx<'_>,
    key: Uuid,
    account: AccountId,
    attempt: Uuid,
    status: i16,
    response: &Value,
) -> Result<bool, DbError> {
    let done = sqlx::query(
        "update game.idempotency set state = 'done', status = $4, response = $5
         where key = $1 and account_id = $2 and attempt = $3 and state = 'pending'",
    )
    .bind(key)
    .bind(account.as_uuid())
    .bind(attempt)
    .bind(status)
    .bind(response)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(done.rows_affected() > 0)
}

/// Releases a claim made with [`begin`] without storing a response, so the
/// client can retry (a request that never ran, or failed before it committed
/// anything). Only the owning `attempt` can release it.
///
/// Writes `game.idempotency`; only a `pending` row is removed.
///
/// # Errors
///
/// [`DbError::Sql`] on a failure.
pub async fn abandon(
    tx: &mut Tx<'_>,
    key: Uuid,
    account: AccountId,
    attempt: Uuid,
) -> Result<(), DbError> {
    sqlx::query(
        "delete from game.idempotency
         where key = $1 and account_id = $2 and attempt = $3 and state = 'pending'",
    )
    .bind(key)
    .bind(account.as_uuid())
    .bind(attempt)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}
