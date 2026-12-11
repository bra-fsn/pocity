//! The ledger. Coins move only through [`post`], which calls `game.post_tx`.
//!
//! `terra_app` cannot write `game.ledger_tx`, `game.ledger_entries`, or
//! `game.balances` directly. Mint and burn counters are recorded on the
//! transaction and emitted when it commits.

use crate::encode::row;
use chrono::{DateTime, Utc};
use serde_json::Value;
use terra_core::domain::{CityId, Coins, GameHour, LedgerAccount, LedgerKind, PlotId, TxId};
use uuid::Uuid;

use crate::Tx;
use crate::error::{DbError, map_sql};

/// One `game.ledger_tx` row.
#[derive(Debug, Clone)]
pub struct LedgerTx {
    /// Column `tx_id`.
    pub tx_id: TxId,
    /// Column `kind`.
    pub kind: LedgerKind,
    /// Column `idem_key`.
    pub idem_key: Option<Uuid>,
    /// Column `tick_hour`.
    pub tick_hour: Option<DateTime<Utc>>,
    /// Column `city_id`.
    pub city_id: Option<CityId>,
    /// Column `plot_id`.
    pub plot_id: Option<PlotId>,
    /// Column `meta`.
    pub meta: Value,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(LedgerTx {
    tx_id,
    kind,
    idem_key,
    tick_hour,
    city_id,
    plot_id,
    meta,
    created_at
});

/// One `game.ledger_entries` row joined to its transaction.
#[derive(Debug, Clone)]
pub struct LedgerEntry {
    /// Column `ledger_entries.tx_id`.
    pub tx_id: TxId,
    /// Column `line`.
    pub line: i32,
    /// Column `account`.
    pub account: LedgerAccount,
    /// Column `amount`. Positive credits the account.
    pub amount: Coins,
    /// Column `ledger_tx.kind`.
    pub kind: LedgerKind,
    /// Column `ledger_tx.tick_hour`.
    pub tick_hour: Option<DateTime<Utc>>,
    /// Column `ledger_tx.created_at`.
    pub created_at: DateTime<Utc>,
}

row!(LedgerEntry {
    tx_id,
    line,
    account,
    amount,
    kind,
    tick_hour,
    created_at
});

/// One `game.balances` row.
#[derive(Debug, Clone, Copy)]
pub struct Balance {
    /// Column `account`.
    pub account: LedgerAccount,
    /// Column `balance`, in centi-coins.
    pub balance: Coins,
}

row!(Balance { account, balance });

/// The result of [`post_ex`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Posted {
    /// The transaction id, new or existing.
    pub tx_id: TxId,
    /// `true` when this call inserted the transaction, `false` when the
    /// idempotency key had already been posted and nothing changed.
    pub inserted: bool,
}

/// Namespace for keys derived with [`derive_key`].
const KEY_NS: Uuid = Uuid::from_u128(0x7465_7272_6173_7465_6164_0000_6b65_7973);

/// A stable idempotency key for `purpose` under `base`: `uuid_v5(base, purpose)`.
///
/// Use it to give each leg of a multi-post operation its own key from one
/// request key, so a replay of the request replays every leg and a reused key
/// can never collide across kinds. `post` raises `idem_kind_mismatch` when a
/// key comes back with a different kind.
#[must_use]
pub fn derive_key(base: Uuid, purpose: &str) -> Uuid {
    Uuid::new_v5(&base, purpose.as_bytes())
}

/// The starter grant key for an account's current life: one grant per
/// account and `fresh_start_at`.
///
/// Onboarding must use this key. Re-onboarding after an admin reset leaves
/// `fresh_start_at` as it was, so it replays the original grant instead of
/// minting a second one. A fresh start (or an erase) sets a new
/// `fresh_start_at`, so the next onboarding gets a grant of its own.
/// `None` (never started over) keeps the original per-account key.
#[must_use]
pub fn starter_grant_key(
    account: terra_core::domain::AccountId,
    fresh_start_at: Option<DateTime<Utc>>,
) -> Uuid {
    let name = match fresh_start_at {
        None => format!("starter_grant:{account}"),
        Some(at) => format!("starter_grant:{account}:{}", at.timestamp_micros()),
    };
    Uuid::new_v5(&KEY_NS, name.as_bytes())
}

/// Posts a balanced transaction and remembers mint and burn totals.
///
/// Same as [`post_ex`], returning only the id.
///
/// # Errors
///
/// See [`post_ex`].
pub async fn post(
    tx: &mut Tx<'_>,
    kind: LedgerKind,
    idem: Option<Uuid>,
    tick_hour: Option<GameHour>,
    city: Option<CityId>,
    plot: Option<&PlotId>,
    meta: &Value,
    lines: &[(LedgerAccount, Coins)],
) -> Result<TxId, DbError> {
    post_ex(tx, kind, idem, tick_hour, city, plot, meta, lines)
        .await
        .map(|posted| posted.tx_id)
}

/// Posts a balanced transaction and reports whether it was inserted.
///
/// Calls `game.post_tx_ex`. A repeat `idem` returns the existing id with
/// `inserted == false`; the coins are not counted again, and the check is made
/// by the database in the same statement, so two racing replays cannot both
/// count. The counters move when the surrounding [`Tx`] commits, so a rollback
/// does not publish coins that never landed.
///
/// `player:`, `escrow:`, and `deposit:` are supported. A negative balance on
/// those accounts is [`DbError::InsufficientFunds`], and the savepoint keeps
/// the caller's transaction usable. `system:` accounts keep no balance row.
///
/// Writes `game.ledger_tx`, `game.ledger_entries`, and `game.balances` inside
/// `game.post_tx_ex`, which locks balance rows in account order. Does not lock
/// anything else.
///
/// # Errors
///
/// Returns [`DbError::Unbalanced`] when there are fewer than two lines or the
/// amounts do not sum to zero, [`DbError::InsufficientFunds`] on an overdraft,
/// [`DbError::Constraint`]`("idem_kind_mismatch")` when `idem` was already used
/// by a transaction of another kind, and [`DbError::Sql`] for any other
/// failure.
pub async fn post_ex(
    tx: &mut Tx<'_>,
    kind: LedgerKind,
    idem: Option<Uuid>,
    tick_hour: Option<GameHour>,
    city: Option<CityId>,
    plot: Option<&PlotId>,
    meta: &Value,
    lines: &[(LedgerAccount, Coins)],
) -> Result<Posted, DbError> {
    check_balanced(lines)?;
    let accounts: Vec<String> = lines
        .iter()
        .map(|(account, _)| account.to_string())
        .collect();
    let amounts: Vec<i64> = lines.iter().map(|(_, amount)| amount.centi()).collect();
    let hour = tick_hour.map(GameHour::start);

    crate::encode::query("savepoint terra_db_post")
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    let posted: Result<(Uuid, bool), sqlx::Error> = sqlx::query_as(
        "select tx_id, inserted from game.post_tx_ex($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(kind.as_str())
    .bind(idem)
    .bind(hour)
    .bind(city.map(CityId::get))
    .bind(plot.map(PlotId::as_str))
    .bind(meta)
    .bind(&accounts)
    .bind(&amounts)
    .fetch_one(tx.as_executor())
    .await;

    let (tx_id, inserted) = match posted {
        Ok(row) => {
            crate::encode::query("release savepoint terra_db_post")
                .execute(tx.as_executor())
                .await
                .map_err(map_sql)?;
            row
        }
        Err(err) => {
            let mapped = map_sql(err);
            crate::encode::query("rollback to savepoint terra_db_post")
                .execute(tx.as_executor())
                .await
                .map_err(map_sql)?;
            return Err(mapped);
        }
    };

    if inserted {
        tx.mark_posted();
        let (minted, burned) = supply_delta(lines);
        tx.record_supply(kind.as_str(), minted, burned);
    }
    Ok(Posted {
        tx_id: TxId::from_uuid(tx_id),
        inserted,
    })
}

/// Moves `amount` from `from` to `to` as two ledger lines.
///
/// Calls [`post`]. `amount` must be positive. The same tables and locks apply.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("amount")` when `amount` is not positive,
/// plus the errors of [`post`].
pub async fn transfer(
    tx: &mut Tx<'_>,
    from: LedgerAccount,
    to: LedgerAccount,
    amount: Coins,
    kind: LedgerKind,
    idem: Option<Uuid>,
    tick_hour: Option<GameHour>,
    city: Option<CityId>,
    plot: Option<&PlotId>,
    meta: &Value,
) -> Result<TxId, DbError> {
    if amount.centi() <= 0 {
        return Err(DbError::Constraint("amount".to_owned()));
    }
    let debit = Coins::from_centi(
        amount
            .centi()
            .checked_neg()
            .ok_or_else(|| DbError::Constraint("amount".to_owned()))?,
    );
    let lines = [(from, debit), (to, amount)];
    post(tx, kind, idem, tick_hour, city, plot, meta, &lines).await
}

/// Balance of one account. A missing row is zero.
///
/// Reads `game.balances`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn balance(tx: &mut Tx<'_>, account: &LedgerAccount) -> Result<Coins, DbError> {
    let value: Option<i64> =
        crate::encode::query_scalar("select balance from game.balances where account = $1")
            .bind(account.to_string())
            .fetch_optional(tx.as_executor())
            .await
            .map_err(map_sql)?;
    Ok(value.map_or(Coins::ZERO, Coins::from_centi))
}

/// Locks the balance rows of `accounts` (`for update`, in account order, the
/// order `game.post_tx` uses), so a concurrent post to them waits until this
/// transaction ends. Missing rows are skipped.
///
/// Take it first when a read of other tables must stay valid against a post
/// to these accounts, for example before releasing escrow.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a lock or read failure, and
/// [`DbError::Conflict`] when the lock wait times out.
pub async fn lock_balances(tx: &mut Tx<'_>, accounts: &[LedgerAccount]) -> Result<(), DbError> {
    if accounts.is_empty() {
        return Ok(());
    }
    let keys: Vec<String> = accounts.iter().map(ToString::to_string).collect();
    // `game.lock_balances` is a definer function: the app role cannot lock the
    // rows itself.
    crate::encode::query("select game.lock_balances($1)")
        .bind(&keys)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    Ok(())
}

/// Balances in the same order as `accounts`. Missing rows are zero.
///
/// Reads `game.balances`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn balances(tx: &mut Tx<'_>, accounts: &[LedgerAccount]) -> Result<Vec<Coins>, DbError> {
    if accounts.is_empty() {
        return Ok(Vec::new());
    }
    let keys: Vec<String> = accounts.iter().map(ToString::to_string).collect();
    let rows: Vec<StoredBalance> = crate::encode::query_as(
        "select account, balance from game.balances where account = any($1)",
    )
    .bind(&keys)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(accounts
        .iter()
        .map(|account| {
            let key = account.to_string();
            rows.iter()
                .find(|row| row.account == key)
                .map_or(Coins::ZERO, |row| row.balance)
        })
        .collect())
}

/// Circulating centi-coins, from `game.coin_supply()`.
///
/// Reads `game.balances` through that function. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn coin_supply(tx: &mut Tx<'_>) -> Result<Coins, DbError> {
    let supply: i64 = crate::encode::query_scalar("select game.coin_supply()")
        .fetch_one(tx.as_executor())
        .await
        .map_err(map_sql)?;
    Ok(Coins::from_centi(supply))
}

/// Recent entries for one account, newest first.
///
/// Reads `game.ledger_entries` and `game.ledger_tx`. Does not lock.
/// `since` is inclusive on `ledger_tx.created_at` when set.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("limit")` when `limit` is negative.
pub async fn entries_for(
    tx: &mut Tx<'_>,
    account: &LedgerAccount,
    since: Option<DateTime<Utc>>,
    limit: i64,
) -> Result<Vec<LedgerEntry>, DbError> {
    let limit = crate::error::nonneg_limit(limit)?;
    crate::encode::query_as(
        "select e.tx_id, e.line, e.account, e.amount, t.kind, t.tick_hour, t.created_at
         from game.ledger_entries as e
         join game.ledger_tx as t on t.tx_id = e.tx_id
         where e.account = $1
           and ($2::timestamptz is null or t.created_at >= $2)
         order by t.created_at desc, e.line
         limit $3",
    )
    .bind(account.to_string())
    .bind(since)
    .bind(limit)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

struct StoredBalance {
    account: String,
    balance: Coins,
}

row!(StoredBalance { account, balance });

fn check_balanced(lines: &[(LedgerAccount, Coins)]) -> Result<(), DbError> {
    if lines.len() < 2 {
        return Err(DbError::Unbalanced);
    }
    let sum = lines
        .iter()
        .fold(0_i128, |acc, (_, amount)| acc + i128::from(amount.centi()));
    if sum == 0 {
        Ok(())
    } else {
        Err(DbError::Unbalanced)
    }
}

/// Centi-coins created (`system:mint` debits) and destroyed (`system:burn` credits).
pub(crate) fn supply_delta(lines: &[(LedgerAccount, Coins)]) -> (u64, u64) {
    let mut minted = 0_u64;
    let mut burned = 0_u64;
    for (account, amount) in lines {
        match account {
            LedgerAccount::Mint if amount.centi() < 0 => {
                minted = minted.saturating_add(amount.centi().unsigned_abs());
            }
            LedgerAccount::Burn if amount.centi() > 0 => {
                burned = burned.saturating_add(amount.centi().unsigned_abs());
            }
            LedgerAccount::Mint
            | LedgerAccount::Burn
            | LedgerAccount::Player(_)
            | LedgerAccount::Escrow(_)
            | LedgerAccount::Deposit(_)
            | LedgerAccount::Treasury(_) => {}
        }
    }
    (minted, burned)
}

#[cfg(test)]
mod tests {
    use terra_core::domain::{AccountId, Coins, LedgerAccount, LedgerKind};

    use super::supply_delta;

    #[test]
    fn mint_debits_and_burn_credits_are_counted() {
        let player = LedgerAccount::Player(AccountId::from_uuid(uuid::Uuid::nil()));
        let lines = [
            (LedgerAccount::Mint, Coins::from_centi(-500)),
            (player, Coins::from_centi(400)),
            (LedgerAccount::Burn, Coins::from_centi(100)),
        ];
        assert_eq!(supply_delta(&lines), (500, 100));
        assert!(lines[1].0.to_string().starts_with("player:"));
        let _ = LedgerKind::Wage;
    }

    #[test]
    fn a_deposit_line_does_not_change_supply() {
        let player = LedgerAccount::Player(AccountId::from_uuid(uuid::Uuid::nil()));
        let deposit = LedgerAccount::Deposit(AccountId::from_uuid(uuid::Uuid::nil()));
        let lines = [
            (player, Coins::from_centi(-250)),
            (deposit, Coins::from_centi(250)),
        ];
        assert_eq!(supply_delta(&lines), (0, 0));
    }
}
