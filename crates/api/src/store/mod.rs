//! Database access for the API.
//!
//! All SQL lives in `terra-db`. This module re-exports what the handlers use,
//! so the rest of the crate has one place to import from.

pub use terra_db::accounts::{self, Account, SessionRow};
pub use terra_db::api::civic as civic_api;
pub use terra_db::api::game::away_notifications;
pub use terra_db::api::health::{ping, schema_ready};
pub use terra_db::api::ledger::sales_since;
pub use terra_db::api::market;
pub use terra_db::registry::PoiFilter;
pub use terra_db::{Db, DbError, Tx};
pub use terra_db::{
    avatars, businesses, cities, civic, holdings, notifications, reality, registry, rentals,
};

/// One account by id, or [`DbError::NotFound`].
///
/// # Errors
///
/// [`DbError::NotFound`] when the id is unknown, or a read failure.
pub async fn require_account(
    db: &Db,
    id: terra_core::domain::AccountId,
) -> Result<accounts::Account, DbError> {
    db.with_conn(async |tx| accounts::account(tx, id).await)
        .await?
        .ok_or(DbError::NotFound)
}

/// An account's three ledger balances, in centi-coins.
#[derive(Debug, Clone, Copy)]
pub struct Wallet {
    /// The spendable balance.
    pub balance: i64,
    /// Coins held for open bids.
    pub escrow: i64,
    /// Coins on deposit.
    pub deposit: i64,
}

/// Reads the player, escrow and deposit balances of `account` in one query.
///
/// # Errors
///
/// [`DbError`] on a read failure.
pub async fn wallet(db: &Db, account: terra_core::domain::AccountId) -> Result<Wallet, DbError> {
    use terra_core::domain::LedgerAccount;
    let held = [
        LedgerAccount::Player(account),
        LedgerAccount::Escrow(account),
        LedgerAccount::Deposit(account),
    ];
    let rows = db
        .with_conn(async |tx| terra_db::ledger::balances(tx, &held).await)
        .await?;
    let centi = |index: usize| rows.get(index).map_or(0, |coins| coins.centi());
    Ok(Wallet {
        balance: centi(0),
        escrow: centi(1),
        deposit: centi(2),
    })
}
