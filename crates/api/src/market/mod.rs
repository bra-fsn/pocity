//! Market, auctions, rentals, holdings, and the bank.
//!
//! [`rent_home`] and [`buy_plot`] run inside the caller's transaction.
//! HTTP handlers open their own transaction, retry a conflict twice more,
//! then commit.

mod econ;
pub(crate) mod flow;
mod live;
pub(crate) mod model;
mod pricing;
pub(crate) mod rules;
mod store;

use std::sync::Arc;

use terra_core::domain::{AccountId, Coins, PlotId, RentalId};
use uuid::Uuid;

use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Tx;

/// Rents a home inside `tx`.
///
/// `onboarding` skips the same-city check. The avatar row already exists.
///
/// # Errors
///
/// `not_in_city`, `not_for_sale`, `already_owned`, `insufficient_funds`,
/// `plot_frozen`, `not_found`.
#[allow(clippy::too_many_arguments)]
pub async fn rent_home(
    state: &AppState,
    tx: &mut Tx<'_>,
    account: AccountId,
    plot_id: &PlotId,
    rental_id: Option<RentalId>,
    idem: Uuid,
    onboarding: bool,
) -> Result<(), ApiError> {
    let bundle = state.config.current();
    let mut store = live::LiveStore::new(tx, Arc::clone(&bundle));
    let pricing = live::LivePricing::new(bundle);
    flow::rent(
        &mut store,
        &pricing,
        account,
        plot_id,
        rental_id,
        idem,
        onboarding,
        state.now(),
    )
    .await?;
    Ok(())
}

/// Buys an NPC plot inside `tx`.
///
/// `onboarding` moves the avatar in as the owner. `max_price` of `None`
/// skips the price cap, which is how onboarding calls this.
///
/// # Errors
///
/// `public_building`, `already_owned`, `price_changed`, `insufficient_funds`,
/// `plot_frozen`, `not_found`.
#[allow(clippy::too_many_arguments)]
pub async fn buy_plot(
    state: &AppState,
    tx: &mut Tx<'_>,
    account: AccountId,
    plot_id: &PlotId,
    max_price: Option<Coins>,
    mortgage: bool,
    idem: Uuid,
    onboarding: bool,
) -> Result<(), ApiError> {
    let bundle = state.config.current();
    let mut store = live::LiveStore::new(tx, Arc::clone(&bundle));
    let pricing = live::LivePricing::new(bundle);
    flow::buy(
        &mut store,
        &pricing,
        account,
        plot_id,
        max_price,
        mortgage,
        idem,
        onboarding,
        state.now(),
    )
    .await?;
    Ok(())
}

/// Opens a transaction, runs `body`, and commits. A `conflict` is tried up to
/// three times.
macro_rules! market_tx {
    ($state:expr, |$tx:ident, $store:ident, $pricing:ident| $body:block) => {{
        let bundle = $state.config.current();
        let mut tries = 0u8;
        loop {
            tries += 1;
            let mut $tx = match $state.db.tx().await {
                Ok(tx) => tx,
                Err(crate::store::DbError::Conflict) if tries < 3 => continue,
                Err(err) => return Err(crate::error::ApiError::from(err)),
            };
            let mut $store =
                crate::market::live::LiveStore::new(&mut $tx, std::sync::Arc::clone(&bundle));
            let $pricing = crate::market::live::LivePricing::new(std::sync::Arc::clone(&bundle));
            let result: Result<_, crate::error::ApiError> = async { $body }.await;
            match result {
                Ok(value) => match $tx.commit().await {
                    Ok(()) => break value,
                    Err(crate::store::DbError::Conflict) if tries < 3 => continue,
                    Err(err) => return Err(crate::error::ApiError::from(err)),
                },
                Err(crate::error::ApiError::Conflict) if tries < 3 => continue,
                Err(err) => return Err(err),
            }
        }
    }};
}

pub(crate) mod handlers;

#[cfg(test)]
mod http_tests;
