//! Player-facing reads with no counterpart in the shared modules.
//!
//! Avatars, holdings, businesses, cities, councils, notifications and
//! reality snapshots are read through [`crate::avatars`], [`crate::holdings`],
//! [`crate::businesses`], [`crate::cities`], [`crate::civic`],
//! [`crate::notifications`] and [`crate::reality`].

use chrono::{DateTime, Utc};
use terra_core::domain::AccountId;

use crate::error::map_sql as map_db;
use crate::notifications::Notification;
use crate::{DbError, Tx};

/// Away-from-keyboard events after `since`.
///
/// Reads `game.notifications` for bankruptcies, fire sales, and demolitions.
///
/// # Errors
///
/// Returns [`DbError`] on a read failure.
pub async fn away_notifications(
    tx: &mut Tx<'_>,
    account: AccountId,
    since: DateTime<Utc>,
) -> Result<Vec<Notification>, DbError> {
    crate::encode::query_as(
        "SELECT id, account_id, kind, payload, read_at, created_at
         FROM game.notifications
         WHERE account_id = $1
           AND created_at > $2
           AND kind IN ('bankrupt', 'fire_sale_sold', 'demolished')
         ORDER BY created_at",
    )
    .bind(account)
    .bind(since)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_db)
}
