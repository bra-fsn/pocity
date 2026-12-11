//! Ledger reads for the api that [`crate::ledger`] does not cover. Balances
//! are [`crate::ledger::balance`]; money moves only through that module.

use chrono::{DateTime, Utc};
use terra_core::domain::LedgerAccount;

use crate::error::map_sql as map_db;
use crate::{Db, DbError};

/// Sales that credited the player after `since`.
///
/// Reads `game.ledger_tx` and `game.ledger_entries`.
///
/// # Errors
///
/// Returns [`DbError`] on a read failure.
pub async fn sales_since(
    db: &Db,
    account: &LedgerAccount,
    since: DateTime<Utc>,
) -> Result<Vec<(String, String, i64)>, DbError> {
    let rows: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT t.plot_id, t.kind, e.amount
         FROM game.ledger_tx AS t
         JOIN game.ledger_entries AS e ON e.tx_id = t.tx_id
         WHERE e.account = $1
           AND e.amount > 0
           AND t.created_at > $2
           AND t.plot_id IS NOT NULL
           AND t.kind IN ('plot_sell_npc', 'plot_p2p', 'fire_sale')",
    )
    .bind(account.to_string())
    .bind(since)
    .fetch_all(db.pool())
    .await
    .map_err(map_db)?;
    Ok(rows)
}
