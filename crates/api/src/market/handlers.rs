//! Transactional entry points for the market routes.
//!
//! Each function opens one transaction (retried on `conflict`), runs the
//! generic flow against the live store, and commits. Events go out after
//! the commit, from [`publish`].

use serde_json::{Value, json};
use terra_core::domain::{AccountId, AuctionId, Coins, PlotId, RentalId};
use uuid::Uuid;

use super::flow::{self, Upgrade};
use super::model::{
    AuctionBody, BBox, BidBody, BuyableBody, HoldingBody, ListedUnits, MortgageRowBody, MyRentals,
    Outcome, QuoteBody, RentalSearch, WalletBody,
};
use crate::error::ApiError;
use crate::state::AppState;
use crate::{events, store};

/// `GET /market/quote/{plot_id}`.
pub(crate) async fn quote(state: &AppState, plot_id: &PlotId) -> Result<QuoteBody, ApiError> {
    let now = state.now();
    Ok(market_tx!(state, |tx, store, pricing| {
        flow::quote(&mut store, &pricing, plot_id, now).await
    }))
}

/// `POST /market/buy`.
pub(crate) async fn buy(
    state: &AppState,
    account: AccountId,
    plot_id: &PlotId,
    max_price: Coins,
    mortgage: bool,
    idem: Uuid,
) -> Result<(), ApiError> {
    let now = state.now();
    let outcome = market_tx!(state, |tx, store, pricing| {
        flow::buy(
            &mut store,
            &pricing,
            account,
            plot_id,
            Some(max_price),
            mortgage,
            idem,
            false,
            now,
        )
        .await
    });
    publish(state, account, &outcome).await;
    Ok(())
}

/// `POST /market/sell-back`.
pub(crate) async fn sell_back(
    state: &AppState,
    account: AccountId,
    plot_id: &PlotId,
    confirm_homeless: bool,
    idem: Uuid,
) -> Result<(), ApiError> {
    let now = state.now();
    let outcome = market_tx!(state, |tx, store, pricing| {
        flow::sell_back(
            &mut store,
            &pricing,
            account,
            plot_id,
            confirm_homeless,
            idem,
            now,
        )
        .await
    });
    publish(state, account, &outcome).await;
    Ok(())
}

/// `POST /market/listings`.
pub(crate) async fn create_listing(
    state: &AppState,
    account: AccountId,
    plot_id: &PlotId,
    ask: Coins,
) -> Result<(), ApiError> {
    let now = state.now();
    let outcome = market_tx!(state, |tx, store, pricing| {
        flow::create_listing(&mut store, &pricing, account, plot_id, ask, now).await
    });
    publish(state, account, &outcome).await;
    Ok(())
}

/// `DELETE /market/listings/{plot_id}`.
pub(crate) async fn delete_listing(
    state: &AppState,
    account: AccountId,
    plot_id: &PlotId,
) -> Result<(), ApiError> {
    let outcome = market_tx!(state, |tx, store, pricing| {
        let _ = &pricing;
        flow::delete_listing(&mut store, account, plot_id).await
    });
    publish(state, account, &outcome).await;
    Ok(())
}

/// `POST /market/listings/{plot_id}/buy`.
pub(crate) async fn buy_listing(
    state: &AppState,
    account: AccountId,
    plot_id: &PlotId,
    max_price: Coins,
    idem: Uuid,
) -> Result<(), ApiError> {
    let now = state.now();
    let outcome = market_tx!(state, |tx, store, pricing| {
        flow::buy_listing(&mut store, &pricing, account, plot_id, max_price, idem, now).await
    });
    publish(state, account, &outcome).await;
    Ok(())
}

/// `GET /auctions`.
pub(crate) async fn auctions(state: &AppState, bbox: BBox) -> Result<Vec<AuctionBody>, ApiError> {
    Ok(market_tx!(state, |tx, store, pricing| {
        let _ = &pricing;
        flow::auctions(&mut store, bbox).await
    }))
}

/// `POST /auctions/{id}/bids`.
pub(crate) async fn place_bid(
    state: &AppState,
    account: AccountId,
    auction_id: AuctionId,
    amount: Coins,
    idem: Uuid,
) -> Result<BidBody, ApiError> {
    let now = state.now();
    let (body, outcome) = market_tx!(state, |tx, store, pricing| {
        flow::place_bid(&mut store, &pricing, account, auction_id, amount, idem, now).await
    });
    publish(state, account, &outcome).await;
    Ok(body)
}

/// `GET /rentals/search`.
pub(crate) async fn search(
    state: &AppState,
    account: AccountId,
    bbox: BBox,
    max_rent: Option<Coins>,
    min_area: Option<f64>,
    near_work: bool,
) -> Result<RentalSearch, ApiError> {
    let now = state.now();
    Ok(market_tx!(state, |tx, store, pricing| {
        flow::search(
            &mut store, &pricing, account, bbox, max_rent, min_area, near_work, now,
        )
        .await
    }))
}

/// `POST /rentals/rent`.
pub(crate) async fn rent(
    state: &AppState,
    account: AccountId,
    plot_id: &PlotId,
    rental_id: Option<RentalId>,
    idem: Uuid,
) -> Result<(), ApiError> {
    let now = state.now();
    let outcome = market_tx!(state, |tx, store, pricing| {
        flow::rent(
            &mut store, &pricing, account, plot_id, rental_id, idem, false, now,
        )
        .await
    });
    publish(state, account, &outcome).await;
    Ok(())
}

/// `POST /rentals/vacate`.
pub(crate) async fn vacate(state: &AppState, account: AccountId) -> Result<(), ApiError> {
    let now = state.now();
    let outcome = market_tx!(state, |tx, store, pricing| {
        let _ = &pricing;
        flow::vacate(&mut store, account, now).await
    });
    publish(state, account, &outcome).await;
    Ok(())
}

/// `POST /rentals/list`.
pub(crate) async fn list_units(
    state: &AppState,
    account: AccountId,
    plot_id: &PlotId,
    rent_per_day: Coins,
    units: Option<u32>,
) -> Result<ListedUnits, ApiError> {
    let now = state.now();
    let (listed, outcome) = market_tx!(state, |tx, store, pricing| {
        flow::list_units(
            &mut store,
            &pricing,
            account,
            plot_id,
            rent_per_day,
            units,
            now,
        )
        .await
    });
    publish(state, account, &outcome).await;
    Ok(listed)
}

/// `DELETE /rentals/{id}`.
pub(crate) async fn delete_rental(
    state: &AppState,
    account: AccountId,
    rental_id: RentalId,
) -> Result<(), ApiError> {
    market_tx!(state, |tx, store, pricing| {
        let _ = &pricing;
        flow::delete_rental(&mut store, account, rental_id).await
    });
    Ok(())
}

/// `POST /holdings/{plot_id}/upgrade`.
pub(crate) async fn upgrade(
    state: &AppState,
    account: AccountId,
    plot_id: &PlotId,
    kind: &Upgrade,
    idem: Uuid,
) -> Result<(), ApiError> {
    let now = state.now();
    let outcome = market_tx!(state, |tx, store, pricing| {
        flow::upgrade(
            &mut store,
            &pricing,
            account,
            plot_id,
            kind.clone(),
            idem,
            now,
        )
        .await
    });
    publish(state, account, &outcome).await;
    Ok(())
}

/// `POST /holdings/{plot_id}/repair`.
pub(crate) async fn repair(
    state: &AppState,
    account: AccountId,
    plot_id: &PlotId,
    idem: Uuid,
) -> Result<(), ApiError> {
    let now = state.now();
    let outcome = market_tx!(state, |tx, store, pricing| {
        flow::repair(&mut store, &pricing, account, plot_id, idem, now).await
    });
    publish(state, account, &outcome).await;
    Ok(())
}

/// `POST /holdings/{plot_id}/insurance`.
pub(crate) async fn insure(
    state: &AppState,
    account: AccountId,
    plot_id: &PlotId,
    on: bool,
) -> Result<(), ApiError> {
    let outcome = market_tx!(state, |tx, store, pricing| {
        let _ = &pricing;
        flow::insure(&mut store, account, plot_id, on).await
    });
    publish(state, account, &outcome).await;
    Ok(())
}

/// `POST /bank/deposit` and `/withdraw`.
pub(crate) async fn bank(
    state: &AppState,
    account: AccountId,
    amount: Coins,
    deposit: bool,
    idem: Uuid,
) -> Result<WalletBody, ApiError> {
    let wallet = market_tx!(state, |tx, store, pricing| {
        if deposit {
            flow::deposit(&mut store, &pricing, account, amount, idem).await
        } else {
            flow::withdraw(&mut store, &pricing, account, amount, idem).await
        }
    });
    events::player_state(
        state,
        account,
        json!({
            "wallet": {
                "balance": wallet.balance,
                "escrow": wallet.escrow,
                "deposit": wallet.deposit,
            },
        }),
    )
    .await;
    Ok(wallet)
}

/// `GET /holdings`.
pub(crate) async fn holdings(
    state: &AppState,
    account: AccountId,
) -> Result<Vec<HoldingBody>, ApiError> {
    let now = state.now();
    Ok(market_tx!(state, |tx, store, pricing| {
        flow::holdings(&mut store, &pricing, account, now).await
    }))
}

/// `GET /rentals/mine`.
pub(crate) async fn my_rentals(
    state: &AppState,
    account: AccountId,
) -> Result<MyRentals, ApiError> {
    Ok(market_tx!(state, |tx, store, pricing| {
        let _ = &pricing;
        flow::my_rentals(&mut store, account).await
    }))
}

/// `GET /bank/mortgages`.
pub(crate) async fn mortgages(
    state: &AppState,
    account: AccountId,
) -> Result<Vec<MortgageRowBody>, ApiError> {
    Ok(market_tx!(state, |tx, store, pricing| {
        let _ = &pricing;
        flow::mortgages(&mut store, account).await
    }))
}

/// `GET /market/buyable`.
pub(crate) async fn buyable(
    state: &AppState,
    bbox: BBox,
    max_price: Option<Coins>,
) -> Result<Vec<BuyableBody>, ApiError> {
    let now = state.now();
    Ok(market_tx!(state, |tx, store, pricing| {
        flow::buyable(&mut store, &pricing, bbox, max_price, now).await
    }))
}

/// Publishes after a committed mutation: the caller's state, the city
/// event, and the outbid notification.
async fn publish(state: &AppState, account: AccountId, outcome: &Outcome) {
    if let (Some(city), Some(kind)) = (outcome.city_id, outcome.event) {
        events::city_event(
            state,
            city,
            json!({
                "kind": kind.as_str(),
                "plot_id": outcome.plot_id.as_ref().map(ToString::to_string),
                "data": {},
            }),
        )
        .await;
    }
    let mut payload = json!({ "holdings_changed": outcome.holdings_changed });
    match wallet_json(state, account).await {
        Ok(wallet) => payload["wallet"] = wallet,
        Err(err) => tracing::warn!(error = %err, "wallet for state event"),
    }
    events::player_state(state, account, payload).await;
    if let Some(outbid) = &outcome.outbid {
        let result = notify_outbid(state, outbid).await;
        if let Err(err) = result {
            tracing::warn!(error = %err, "outbid notification");
        }
    }
}

async fn notify_outbid(state: &AppState, outbid: &super::model::Outbid) -> Result<(), ApiError> {
    let mut tx = state.db.tx().await?;
    events::notify(
        state,
        &mut tx,
        outbid.account,
        "outbid",
        &json!({
            "auction_id": outbid.auction_id.as_uuid(),
            "plot_id": outbid.plot_id.to_string(),
            "top_bid": outbid.top_bid.centi(),
        }),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn wallet_json(state: &AppState, account: AccountId) -> Result<Value, ApiError> {
    let wallet = store::wallet(&state.db, account).await?;
    Ok(json!({ "balance": wallet.balance, "escrow": wallet.escrow, "deposit": wallet.deposit }))
}
