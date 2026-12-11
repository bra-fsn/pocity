//! Tick runs and retention.

use crate::encode::row;
use chrono::{DateTime, Utc};
use terra_core::domain::{CityId, GameHour};

use crate::Tx;
use crate::error::{DbError, map_sql};

/// Status stored on `game.tick_runs.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    /// The worker is inside the hour.
    Running,
    /// The hour finished.
    Done,
    /// The hour failed.
    Failed,
}

impl RunStatus {
    /// Wire value stored in `status`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

/// One `game.tick_runs` row.
#[derive(Debug, Clone)]
pub struct TickRun {
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `hour`.
    pub hour: DateTime<Utc>,
    /// Column `started_at`.
    pub started_at: DateTime<Utc>,
    /// Column `finished_at`.
    pub finished_at: Option<DateTime<Utc>>,
    /// Column `status`.
    pub status: String,
    /// Column `error`.
    pub error: Option<String>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(TickRun {
    city_id,
    hour,
    started_at,
    finished_at,
    status,
    error,
    created_at
});

/// Inserts a `running` row. Returns whether this call owns the hour.
///
/// Writes `game.tick_runs`. On conflict does nothing and does not lock the
/// existing row. A failed or still-running hour is not taken over.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn tick_run_start(
    tx: &mut Tx<'_>,
    city_id: CityId,
    hour: GameHour,
) -> Result<bool, DbError> {
    let inserted: Option<i64> = crate::encode::query_scalar(
        "insert into game.tick_runs (city_id, hour, started_at, status)
         values ($1, $2, now(), 'running')
         on conflict (city_id, hour) do nothing
         returning city_id",
    )
    .bind(city_id)
    .bind(hour.start())
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(inserted.is_some())
}

/// Marks a tick run finished.
///
/// Writes `game.tick_runs`. Locks the run row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the hour was never started.
pub async fn tick_run_finish(
    tx: &mut Tx<'_>,
    city_id: CityId,
    hour: GameHour,
    status: RunStatus,
    error: Option<&str>,
) -> Result<(), DbError> {
    let result = crate::encode::query(
        "update game.tick_runs
         set finished_at = now(), status = $3, error = $4
         where city_id = $1 and hour = $2",
    )
    .bind(city_id)
    .bind(hour.start())
    .bind(status.as_str())
    .bind(error)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if result.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

/// Deletes expired idempotency, notification, and hourly rows.
///
/// Calls `game.purge_old`. That function deletes from `game.idempotency`,
/// `game.notifications`, `game.business_hourly`, and `game.city_hourly`.
/// It locks the rows it deletes.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a failure. A null timestamp is a constraint error.
pub async fn purge_old(tx: &mut Tx<'_>, now: DateTime<Utc>) -> Result<(), DbError> {
    crate::encode::query("select game.purge_old($1)")
        .bind(now)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    Ok(())
}
