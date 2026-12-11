//! Mortgages and the deposit mirror.
//!
//! [`upsert_deposit`] does not post a ledger transaction. The caller moves
//! coins between `player:` and `deposit:` through [`crate::ledger`].

use crate::encode::row;
use terra_core::domain::{AccountId, CityId, Coins, MortgageId, PlotId};

use crate::Tx;
use crate::error::{DbError, map_sql};

/// One `game.mortgages` row.
#[derive(Debug, Clone)]
pub struct Mortgage {
    /// Column `mortgage_id`.
    pub mortgage_id: MortgageId,
    /// Column `account_id`.
    pub account_id: AccountId,
    /// Column `plot_id`.
    pub plot_id: PlotId,
    /// Column `principal`.
    pub principal: Coins,
    /// Column `balance`.
    pub balance: Coins,
    /// Column `apr`.
    pub apr: f64,
    /// Column `payment_per_day`.
    pub payment_per_day: Coins,
    /// Column `status`: `active`, `repaid`, or `defaulted`.
    pub status: String,
    /// Column `missed_days`.
    pub missed_days: i16,
    /// Column `created_at`.
    pub created_at: chrono::DateTime<chrono::Utc>,
}

row!(Mortgage {
    mortgage_id,
    account_id,
    plot_id,
    principal,
    balance,
    apr,
    payment_per_day,
    status,
    missed_days,
    created_at
});

/// One `game.deposits` row.
#[derive(Debug, Clone, Copy)]
pub struct Deposit {
    /// Column `account_id`.
    pub account_id: AccountId,
    /// Column `amount`. Mirrors ledger account `deposit:<account>`.
    pub amount: Coins,
    /// Column `apr`.
    pub apr: f64,
    /// Column `created_at`.
    pub created_at: chrono::DateTime<chrono::Utc>,
}

row!(Deposit {
    account_id,
    amount,
    apr,
    created_at
});

const MORTGAGE_COLS: &str = "\
mortgage_id, account_id, plot_id, principal, balance, apr, payment_per_day,
status, missed_days, created_at";

/// Inserts an active mortgage.
///
/// Writes `game.mortgages`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when the account does not exist.
pub async fn create_mortgage(
    tx: &mut Tx<'_>,
    mortgage_id: MortgageId,
    account_id: AccountId,
    plot_id: &PlotId,
    principal: Coins,
    balance: Coins,
    apr: f64,
    payment_per_day: Coins,
) -> Result<Mortgage, DbError> {
    crate::encode::query_as::<Mortgage>(&format!(
        "insert into game.mortgages
            (mortgage_id, account_id, plot_id, principal, balance, apr, payment_per_day)
         values ($1, $2, $3, $4, $5, $6, $7)
         returning {MORTGAGE_COLS}"
    ))
    .bind(mortgage_id)
    .bind(account_id)
    .bind(plot_id)
    .bind(principal)
    .bind(balance)
    .bind(apr)
    .bind(payment_per_day)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Active mortgages on holdings in a city.
///
/// Reads `game.mortgages` and `game.holdings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn active_in_city(tx: &mut Tx<'_>, city_id: CityId) -> Result<Vec<Mortgage>, DbError> {
    crate::encode::query_as::<Mortgage>(&format!(
        "select {cols}
         from game.mortgages as m
         join game.holdings as h on h.plot_id = m.plot_id
         where h.city_id = $1 and m.status = 'active'
         order by m.mortgage_id",
        cols = prefixed_mortgage()
    ))
    .bind(city_id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Marks an active mortgage repaid and zeroes its balance, for a loan the
/// ledger lines of the same request already paid off. Returns whether a
/// mortgage was changed.
///
/// Writes `game.mortgages`. Locks the mortgage row.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a write failure.
pub async fn repay_in_full(tx: &mut Tx<'_>, mortgage_id: MortgageId) -> Result<bool, DbError> {
    let done = crate::encode::query(
        "update game.mortgages set status = 'repaid', balance = 0
         where mortgage_id = $1 and status = 'active'",
    )
    .bind(mortgage_id)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(done.rows_affected() > 0)
}

/// Mortgages for one account, any status, oldest first.
///
/// Reads `game.mortgages`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn mortgages_for(tx: &mut Tx<'_>, account: AccountId) -> Result<Vec<Mortgage>, DbError> {
    crate::encode::query_as::<Mortgage>(&format!(
        "select {MORTGAGE_COLS} from game.mortgages
         where account_id = $1
         order by created_at, mortgage_id"
    ))
    .bind(account)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Applies a payment. A balance that reaches zero is marked `repaid`.
///
/// Writes `game.mortgages`. Locks the mortgage row. Does not post the ledger
/// lines; the caller does that. The caller passes the part of the payment that
/// reduces the balance (clamp it to the balance first, and let the rest, if
/// any, stay with the payer): a payment larger than the balance is rejected
/// rather than silently cut.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the mortgage is not active, and
/// [`DbError::Constraint`]`("amount")` when `amount` is not positive or is
/// larger than the remaining balance.
pub async fn record_payment(
    tx: &mut Tx<'_>,
    mortgage_id: MortgageId,
    amount: Coins,
) -> Result<Mortgage, DbError> {
    if amount.centi() <= 0 {
        return Err(DbError::Constraint("amount".to_owned()));
    }
    let row = crate::encode::query_as::<Mortgage>(&format!(
        "update game.mortgages
         set balance = balance - $2,
             missed_days = 0,
             status = case when balance - $2 = 0 then 'repaid' else status end
         where mortgage_id = $1 and status = 'active' and balance >= $2
         returning {MORTGAGE_COLS}"
    ))
    .bind(mortgage_id)
    .bind(amount)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if let Some(row) = row {
        return Ok(row);
    }
    let active: Option<bool> = sqlx::query_scalar(
        "select true from game.mortgages where mortgage_id = $1 and status = 'active'",
    )
    .bind(mortgage_id.as_uuid())
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if active.is_some() {
        Err(DbError::Constraint("amount".to_owned()))
    } else {
        Err(DbError::NotFound)
    }
}

/// Adds one missed day and returns the new count.
///
/// Writes `game.mortgages`. Locks the mortgage row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the mortgage is not active.
pub async fn record_missed(tx: &mut Tx<'_>, mortgage_id: MortgageId) -> Result<i16, DbError> {
    let days: Option<i16> = crate::encode::query_scalar(
        "update game.mortgages
         set missed_days = missed_days + 1
         where mortgage_id = $1 and status = 'active'
         returning missed_days",
    )
    .bind(mortgage_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    days.ok_or(DbError::NotFound)
}

/// The deposit mirror for an account.
///
/// Reads `game.deposits`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get_deposit(tx: &mut Tx<'_>, account: AccountId) -> Result<Option<Deposit>, DbError> {
    crate::encode::query_as(
        "select account_id, amount, apr, created_at from game.deposits where account_id = $1",
    )
    .bind(account)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Inserts or replaces the deposit mirror.
///
/// Writes `game.deposits`. Locks the deposit row on conflict. Does not post
/// ledger entries.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when the account does not exist.
pub async fn upsert_deposit(
    tx: &mut Tx<'_>,
    account: AccountId,
    amount: Coins,
    apr: f64,
) -> Result<Deposit, DbError> {
    crate::encode::query_as(
        "insert into game.deposits (account_id, amount, apr)
         values ($1, $2, $3)
         on conflict (account_id) do update
           set amount = excluded.amount, apr = excluded.apr
         returning account_id, amount, apr, created_at",
    )
    .bind(account)
    .bind(amount)
    .bind(apr)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

fn prefixed_mortgage() -> String {
    MORTGAGE_COLS
        .split(',')
        .map(str::trim)
        .filter(|col| !col.is_empty())
        .map(|col| format!("m.{col}"))
        .collect::<Vec<_>>()
        .join(", ")
}
