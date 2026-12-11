//! Pool, transaction, and conflict retry.

use std::future::Future;

use sqlx::postgres::PgPoolOptions;
use sqlx::{PgConnection, PgPool, Postgres, Transaction};

use crate::error::{DbError, map_sql};

/// A pool of connections to the game database.
///
/// Repository functions take [`Tx`], opened with [`Db::tx`], so a caller can
/// commit or roll back several writes together.
#[derive(Clone)]
pub struct Db {
    pool: PgPool,
}

impl std::fmt::Debug for Db {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Db")
    }
}

impl Db {
    /// Opens a pool of at most `max_conns` connections.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sql`] when `url` is refused or `max_conns` is zero.
    pub async fn connect(url: &str, max_conns: u32) -> Result<Self, DbError> {
        let pool = PgPoolOptions::new()
            .max_connections(max_conns)
            .connect(url)
            .await
            .map_err(map_sql)?;
        Ok(Self { pool })
    }

    /// A pool that connects on first use. Tests that never touch the database
    /// use this, so they run without one.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sql`] when `url` is not a Postgres URL.
    pub fn connect_lazy(url: &str) -> Result<Self, DbError> {
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect_lazy(url)
            .map_err(map_sql)?;
        Ok(Self { pool })
    }

    /// The pool, for repository code in this crate that reads without a
    /// transaction.
    pub(crate) fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Runs `op` on one pooled connection with no surrounding transaction, so
    /// each statement commits on its own. For single-statement reads and
    /// writes that need no atomicity with anything else.
    ///
    /// # Errors
    ///
    /// [`DbError`] when no connection is available, or whatever `op` returns.
    pub async fn with_conn<T>(
        &self,
        op: impl AsyncFnOnce(&mut Tx<'_>) -> Result<T, DbError>,
    ) -> Result<T, DbError> {
        let mut conn = self.pool.acquire().await.map_err(map_sql)?;
        let mut tx = Tx::borrowed(&mut conn);
        op(&mut tx).await
    }

    /// Starts a transaction. Dropping it rolls the work back.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sql`] when the pool cannot start a transaction.
    pub async fn tx(&self) -> Result<Tx<'_>, DbError> {
        let inner = self.pool.begin().await.map_err(map_sql)?;
        let mut tx = Tx::from_transaction(inner);
        tx.set_lock_timeout(API_LOCK_TIMEOUT_MS).await?;
        Ok(tx)
    }
}

/// Lock wait, in milliseconds, after which a statement of an [`Db::tx`]
/// transaction gives up with [`DbError::Conflict`].
pub const API_LOCK_TIMEOUT_MS: u32 = 3_000;

enum Inner<'a> {
    Owned(Transaction<'a, Postgres>),
    Borrowed(&'a mut PgConnection),
}

/// An open transaction.
///
/// Ledger counters recorded by [`crate::ledger::post`] are emitted when this
/// commits. A rollback, or a drop, discards them with the writes.
///
/// A `Tx` either owns its transaction ([`Db::tx`], [`Tx::from_transaction`])
/// or borrows the connection of one the caller manages ([`Tx::borrowed`]).
/// The second form lets a crate with its own `sqlx` transaction call a
/// repository function without giving up control of the commit; the caller
/// then emits the counters itself with [`Tx::take_supply`].
pub struct Tx<'a> {
    inner: Inner<'a>,
    minted: Vec<(&'static str, u64)>,
    burned: Vec<(&'static str, u64)>,
    /// A ledger transaction was inserted through this `Tx`.
    posted: bool,
}

tokio::task_local! {
    static COMMIT_WATCH: std::sync::Arc<std::sync::atomic::AtomicBool>;
}

/// Runs `fut` and raises `flag` when a [`Tx`] that posted to the ledger
/// commits inside it (on this task).
///
/// The api uses it to tell a request whose money moved from one that failed
/// before committing anything: a 5xx after the flag is raised must keep the
/// idempotency claim and store a success, because retrying would act on the
/// committed state.
pub async fn watch_ledger_commits<F: Future>(
    flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    fut: F,
) -> F::Output {
    COMMIT_WATCH.scope(flag, fut).await
}

impl std::fmt::Debug for Tx<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Tx")
    }
}

/// Coins created and destroyed by the ledger posts of one [`Tx`], by kind.
///
/// Returned by [`Tx::take_supply`]. Call [`Supply::emit`] only after the
/// surrounding transaction has committed.
#[derive(Debug, Default, Clone)]
#[must_use = "emit the counters after the transaction commits"]
pub struct Supply {
    minted: Vec<(&'static str, u64)>,
    burned: Vec<(&'static str, u64)>,
}

impl Supply {
    /// Centi-coins minted, summed over kinds.
    #[must_use]
    pub fn minted_centi(&self) -> u64 {
        self.minted.iter().map(|(_, amount)| *amount).sum()
    }

    /// Centi-coins burned, summed over kinds.
    #[must_use]
    pub fn burned_centi(&self) -> u64 {
        self.burned.iter().map(|(_, amount)| *amount).sum()
    }

    /// Adds minted and burned centi-coins under `kind`, for a post made
    /// outside [`crate::ledger::post`].
    pub fn record(&mut self, kind: &'static str, minted: u64, burned: u64) {
        if minted > 0 {
            self.minted.push((kind, minted));
        }
        if burned > 0 {
            self.burned.push((kind, burned));
        }
    }

    /// Increments `terra_coins_minted_centi_total` and `terra_coins_burned_centi_total`.
    pub fn emit(self) {
        flush_metrics(&self.minted, &self.burned);
    }
}

impl<'a> Tx<'a> {
    /// Wraps a transaction the caller already opened. [`Tx::commit`] commits it.
    #[must_use]
    pub fn from_transaction(inner: Transaction<'a, Postgres>) -> Self {
        Self {
            inner: Inner::Owned(inner),
            minted: Vec::new(),
            burned: Vec::new(),
            posted: false,
        }
    }

    /// Borrows the connection of a transaction the caller keeps.
    ///
    /// Pass `&mut *transaction`. The caller commits or rolls back its own
    /// transaction; [`Tx::commit`] and [`Tx::rollback`] on the result fail with
    /// [`DbError::Constraint`]`("borrowed_tx")`. Take the coin counters with
    /// [`Tx::take_supply`] and emit them after the caller's commit.
    #[must_use]
    pub fn borrowed(conn: &'a mut PgConnection) -> Self {
        Self {
            inner: Inner::Borrowed(conn),
            minted: Vec::new(),
            burned: Vec::new(),
            posted: false,
        }
    }
}

impl Tx<'_> {
    pub(crate) fn as_executor(&mut self) -> &mut PgConnection {
        match &mut self.inner {
            Inner::Owned(tx) => tx,
            Inner::Borrowed(conn) => conn,
        }
    }

    pub(crate) fn mark_posted(&mut self) {
        self.posted = true;
    }

    pub(crate) fn record_supply(&mut self, kind: &'static str, minted: u64, burned: u64) {
        if minted > 0 {
            self.minted.push((kind, minted));
        }
        if burned > 0 {
            self.burned.push((kind, burned));
        }
    }

    /// Bounds how long any statement of this transaction waits for a lock
    /// (`set local lock_timeout`). A statement that waits longer fails with
    /// SQLSTATE `55P03`, which maps to [`DbError::Conflict`], so the caller can
    /// retry or skip instead of queueing behind a long holder or a deadlock.
    ///
    /// # Errors
    ///
    /// [`DbError::Sql`] when the statement fails.
    pub async fn set_lock_timeout(&mut self, millis: u32) -> Result<(), DbError> {
        sqlx::query("select set_config('lock_timeout', $1, true)")
            .bind(millis.to_string())
            .execute(self.as_executor())
            .await
            .map_err(map_sql)?;
        Ok(())
    }

    /// Opens a savepoint. `name` is a fixed identifier chosen by the caller.
    ///
    /// # Errors
    ///
    /// [`DbError::Sql`] when the statement fails.
    pub async fn savepoint(&mut self, name: &'static str) -> Result<(), DbError> {
        crate::encode::query(&format!("savepoint {name}"))
            .execute(self.as_executor())
            .await
            .map_err(map_sql)?;
        Ok(())
    }

    /// Releases a savepoint opened with [`Tx::savepoint`], keeping its work.
    ///
    /// # Errors
    ///
    /// [`DbError::Sql`] when the statement fails.
    pub async fn release_savepoint(&mut self, name: &'static str) -> Result<(), DbError> {
        crate::encode::query(&format!("release savepoint {name}"))
            .execute(self.as_executor())
            .await
            .map_err(map_sql)?;
        Ok(())
    }

    /// Undoes everything since [`Tx::savepoint`] (row writes, locks and ledger
    /// posts) and keeps the savepoint, so the transaction stays usable. Coin
    /// counters recorded since then are not undone: a caller that rolls back
    /// work that posted must take [`Tx::take_supply`] before the savepoint and
    /// restore it, or use [`Tx::supply_mark`] and [`Tx::supply_rewind`].
    ///
    /// # Errors
    ///
    /// [`DbError::Sql`] when the statement fails.
    pub async fn rollback_to_savepoint(&mut self, name: &'static str) -> Result<(), DbError> {
        crate::encode::query(&format!("rollback to savepoint {name}"))
            .execute(self.as_executor())
            .await
            .map_err(map_sql)?;
        Ok(())
    }

    /// How many coin counter entries exist now, for [`Tx::supply_rewind`].
    #[must_use]
    pub fn supply_mark(&self) -> (usize, usize, bool) {
        (self.minted.len(), self.burned.len(), self.posted)
    }

    /// Drops the counter entries added since `mark`: their posts were rolled
    /// back to a savepoint, so they must not be published at commit.
    pub fn supply_rewind(&mut self, mark: (usize, usize, bool)) {
        self.minted.truncate(mark.0);
        self.burned.truncate(mark.1);
        self.posted = mark.2;
    }

    /// Takes the mint and burn totals recorded so far, leaving none behind.
    pub fn take_supply(&mut self) -> Supply {
        Supply {
            minted: std::mem::take(&mut self.minted),
            burned: std::mem::take(&mut self.burned),
        }
    }

    /// Commits the transaction and then increments the coin counters.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sql`] when the commit fails. Counters stay unchanged
    /// in that case. A borrowed `Tx` returns [`DbError::Constraint`]`("borrowed_tx")`.
    pub async fn commit(self) -> Result<(), DbError> {
        let Tx {
            inner,
            minted,
            burned,
            posted,
        } = self;
        match inner {
            Inner::Owned(tx) => tx.commit().await.map_err(map_sql)?,
            Inner::Borrowed(_) => return Err(DbError::Constraint("borrowed_tx".to_owned())),
        }
        if posted {
            let _ =
                COMMIT_WATCH.try_with(|flag| flag.store(true, std::sync::atomic::Ordering::SeqCst));
        }
        flush_metrics(&minted, &burned);
        Ok(())
    }

    /// Rolls the transaction back. Coin counters for this transaction are dropped.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sql`] when the rollback fails. A borrowed `Tx`
    /// returns [`DbError::Constraint`]`("borrowed_tx")`.
    pub async fn rollback(self) -> Result<(), DbError> {
        match self.inner {
            Inner::Owned(tx) => tx.rollback().await.map_err(map_sql),
            Inner::Borrowed(_) => Err(DbError::Constraint("borrowed_tx".to_owned())),
        }
    }
}

pub(crate) fn flush_metrics(minted: &[(&'static str, u64)], burned: &[(&'static str, u64)]) {
    for (kind, amount) in minted {
        metrics::counter!("terra_coins_minted_centi_total", "kind" => *kind).increment(*amount);
    }
    for (kind, amount) in burned {
        metrics::counter!("terra_coins_burned_centi_total", "kind" => *kind).increment(*amount);
    }
}

/// Runs `op` up to `attempts` times, retrying only [`DbError::Conflict`].
///
/// `attempts` is the total number of tries. Zero and one both mean a single
/// try. The closure should open its own transaction: a serialization failure
/// aborts the one it was using.
///
/// # Errors
///
/// Returns the last error when every attempt fails, or the first error that
/// is not [`DbError::Conflict`].
pub async fn with_retry<T, F, Fut>(attempts: u32, mut op: F) -> Result<T, DbError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, DbError>>,
{
    let tries = attempts.max(1);
    let mut done = 0_u32;
    loop {
        match op().await {
            Err(DbError::Conflict) if done + 1 < tries => {
                done += 1;
                tracing::debug!(attempt = done, "retrying database conflict");
            }
            other => return other,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::with_retry;
    use crate::DbError;

    #[tokio::test]
    async fn retries_conflicts_and_then_returns_ok() {
        let calls = AtomicU32::new(0);
        let value = with_retry(3, || {
            let n = calls.fetch_add(1, Ordering::Relaxed);
            async move { if n < 2 { Err(DbError::Conflict) } else { Ok(n) } }
        })
        .await
        .expect("third try succeeds");
        assert_eq!(value, 2);
        assert_eq!(calls.load(Ordering::Relaxed), 3);
    }

    #[tokio::test]
    async fn stops_on_a_non_conflict() {
        let calls = AtomicU32::new(0);
        let err = with_retry(5, || {
            calls.fetch_add(1, Ordering::Relaxed);
            async { Err::<(), _>(DbError::NotFound) }
        })
        .await
        .expect_err("not found");
        assert!(matches!(err, DbError::NotFound));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn zero_attempts_still_runs_once() {
        let calls = AtomicU32::new(0);
        let err = with_retry(0, || {
            calls.fetch_add(1, Ordering::Relaxed);
            async { Err::<(), _>(DbError::Conflict) }
        })
        .await
        .expect_err("conflict");
        assert!(matches!(err, DbError::Conflict));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
}
