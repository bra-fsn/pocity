//! Market operations.
//!
//! Each function expects to run inside one transaction. A committed
//! idempotency key returns without posting again.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use terra_core::domain::{
    AccountId, AuctionId, AuctionStatus, CityId, Coins, Housing, LedgerAccount, LedgerKind,
    MortgageId, PlotId, PlotKind, PlotStatus, RentalId, RentalStatus,
};

use super::model::{
    AskBody, AuctionBody, BidBody, BuyableBody, CitySnap, ClusterBody, Holding, HoldingBody,
    HoldingUnitBody, ListedUnits, Mortgage, MortgageBody, MortgageRowBody, MyRentals, Outbid,
    Outcome, PlotSnap, QuoteBody, Rental, RentalBody, RentalItemBody, RentalSearch, TenantBody,
    WalletBody,
};
use super::pricing::Pricing;
use super::rules::{self, CLUSTER_DIAGONAL_M, CLUSTER_GRID_DEG, NPC_BUILDING_CAP, NPC_ITEM_CAP};
use super::store::MarketStore;
use crate::error::ApiError;

/// The ledger key of one leg of a request: `derive_key(request_key, kind)`.
///
/// `idem` is the request's base key (the client key bound to the account, see
/// [`crate::extract::ledger_base_key`]), so a replay finds exactly the legs
/// the first attempt posted, and a leg of one kind can never collide with a
/// leg of another.
pub(crate) fn leg(idem: Uuid, kind: LedgerKind) -> Uuid {
    terra_db::ledger::derive_key(idem, kind.as_str())
}

/// Runs a [`pay`] call. A leg that was already posted means another attempt
/// of the same request won the race: the caller returns `$replay` and writes
/// nothing more.
macro_rules! paid {
    ($call:expr, $replay:expr) => {
        match $call.await {
            Ok(()) => {}
            Err(ApiError::Replayed) => return Ok($replay),
            Err(err) => return Err(err),
        }
    };
}

#[allow(clippy::too_many_arguments)] // mirrors the SQL column list
/// Buy an NPC building.
///
/// # Errors
///
/// See the market route table: `public_building`, `already_owned`,
/// `price_changed`, `insufficient_funds`, `plot_frozen`.
pub async fn buy<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    plot_id: &PlotId,
    max_price: Option<Coins>,
    mortgage: bool,
    idem: Uuid,
    onboarding: bool,
    now: DateTime<Utc>,
) -> Result<Outcome, ApiError> {
    if store.posted(leg(idem, LedgerKind::PlotBuyNpc)).await? {
        return Ok(Outcome::quiet(None, Some(plot_id.clone())));
    }
    let world = load(store, plot_id).await?;
    // Another attempt of this request may have committed while this one
    // waited for the row lock above; its leg is then already in the ledger.
    if store.posted(leg(idem, LedgerKind::PlotBuyNpc)).await? {
        return Ok(Outcome::quiet(None, Some(plot_id.clone())));
    }
    ensure_mutable(world.holding.as_ref())?;
    if is_public(&world.plot) {
        return Err(ApiError::PublicBuilding);
    }
    if let Some(holding) = &world.holding {
        return Err(owned_error(holding));
    }
    let value = pricing.value(&world.plot, &world.city, &world.reality)?;
    let quote = pricing.quote(&world.plot, &world.city, &world.reality, None, now)?;
    if max_price.is_some_and(|cap| quote.buy > cap) {
        return Err(ApiError::PriceChanged);
    }
    let offer = pricing.mortgage(value, &world.reality)?;
    let (lines, principal) = if mortgage {
        let principal = if offer.max_principal > quote.buy {
            quote.buy
        } else {
            offer.max_principal
        };
        (
            rules::mortgage_buy_lines(account, quote.buy, principal).map_err(ApiError::internal)?,
            principal,
        )
    } else {
        (
            rules::npc_buy_lines(account, quote.buy).map_err(ApiError::internal)?,
            Coins::ZERO,
        )
    };
    paid!(
        pay(
            store,
            account,
            LedgerKind::PlotBuyNpc,
            idem,
            Some(world.city.city_id),
            Some(plot_id),
            json!({
                "principal": principal.centi(),
            }),
            &lines,
        ),
        Outcome::quiet(None, Some(plot_id.clone()))
    );
    let mut acquired = world.plot.clone();
    acquired.condition = pricing.npc_condition(&world.plot);
    store
        .insert_holding(&acquired, account, quote.buy, now)
        .await?;
    if mortgage && principal.centi() > 0 {
        store
            .insert_mortgage(Mortgage {
                mortgage_id: MortgageId::from_uuid(Uuid::now_v7()),
                account_id: account,
                plot_id: plot_id.clone(),
                principal,
                balance: principal,
                apr: offer.apr,
                payment_per_day: rules::annuity_per_day(
                    principal,
                    offer.apr,
                    pricing.rates().term_days,
                )
                .map_err(ApiError::internal)?,
                missed_days: 0,
                status: "active".to_owned(),
            })
            .await?;
    }
    if onboarding {
        store
            .set_home(
                account,
                Housing::Owner,
                Some(plot_id.clone()),
                Some((world.plot.lon, world.plot.lat)),
            )
            .await?;
    }
    Ok(sold(world.city.city_id, plot_id, onboarding))
}

/// Sell a building back to the NPC market.
///
/// # Errors
///
/// `not_owner`, `would_be_homeless`, `not_for_sale`, `insufficient_funds`
/// when the proceeds do not cover the mortgage, `plot_frozen`.
pub async fn sell_back<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    plot_id: &PlotId,
    confirm_homeless: bool,
    idem: Uuid,
    now: DateTime<Utc>,
) -> Result<Outcome, ApiError> {
    if store.posted(leg(idem, LedgerKind::PlotSellNpc)).await? {
        return Ok(Outcome::quiet(None, Some(plot_id.clone())));
    }
    let world = load(store, plot_id).await?;
    // Another attempt of this request may have committed while this one
    // waited for the row lock above; its leg is then already in the ledger.
    if store.posted(leg(idem, LedgerKind::PlotSellNpc)).await? {
        return Ok(Outcome::quiet(None, Some(plot_id.clone())));
    }
    ensure_mutable(world.holding.as_ref())?;
    let holding = world.holding.as_ref().ok_or(ApiError::NotOwner)?;
    if holding.owner != Some(account) || holding.status != PlotStatus::Owned {
        return Err(ApiError::NotOwner);
    }
    if store.open_auction(plot_id).await?.is_some() {
        return Err(ApiError::NotForSale);
    }
    let avatar = store.avatar(account).await?;
    let is_home = avatar
        .as_ref()
        .is_some_and(|row| row.home_plot_id.as_ref() == Some(plot_id));
    if is_home && !confirm_homeless {
        return Err(ApiError::WouldBeHomeless);
    }
    let quote = pricing.quote(
        &world.plot,
        &world.city,
        &world.reality,
        Some(holding.acquired_at),
        now,
    )?;
    let repay = active_balance(store, account, plot_id).await?;
    if repay > quote.sell_back {
        return Err(ApiError::InsufficientFunds {
            needed: Some(repay.centi()),
        });
    }
    let lines =
        rules::sell_back_lines(account, quote.sell_back, repay).map_err(ApiError::internal)?;
    paid!(
        pay(
            store,
            account,
            LedgerKind::PlotSellNpc,
            idem,
            Some(world.city.city_id),
            Some(plot_id),
            json!({
                "gross": quote.sell_back.centi(),
                "mortgage_payment": repay.centi(),
            }),
            &lines,
        ),
        Outcome::quiet(None, Some(plot_id.clone()))
    );
    settle_mortgage(store, account, plot_id).await?;
    release_plot(store, plot_id, now).await?;
    if is_home {
        store
            .set_home(account, Housing::Homeless, None, None)
            .await?;
    }
    let mut outcome = sold(world.city.city_id, plot_id, is_home);
    outcome.event = Some(super::model::CityEventKind::PlotSold);
    Ok(outcome)
}

/// List a building for a P2P sale.
///
/// # Errors
///
/// `not_owner`, `validation` when the ask is outside the band, `plot_frozen`.
pub async fn create_listing<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    plot_id: &PlotId,
    ask: Coins,
    now: DateTime<Utc>,
) -> Result<Outcome, ApiError> {
    let world = owned(store, account, plot_id).await?;
    if store.open_auction(plot_id).await?.is_some() {
        return Err(ApiError::NotForSale);
    }
    if ask.centi() <= 0 {
        return Err(field("ask_price"));
    }
    let value = pricing.value(&world.plot, &world.city, &world.reality)?;
    if !pricing.ask_allowed(ask, value)? {
        return Err(field("ask_price"));
    }
    if store.listing(plot_id).await?.is_some() {
        store.delete_listing(plot_id).await?;
    }
    store.insert_listing(plot_id, account, ask).await?;
    let _ = now;
    Ok(event_outcome(
        world.city.city_id,
        plot_id,
        super::model::CityEventKind::PlotListed,
    ))
}

/// Withdraw a P2P ask.
///
/// # Errors
///
/// `not_owner`, `not_found`, `plot_frozen`.
pub async fn delete_listing<S: MarketStore>(
    store: &mut S,
    account: AccountId,
    plot_id: &PlotId,
) -> Result<Outcome, ApiError> {
    let world = owned(store, account, plot_id).await?;
    let listing = store.listing(plot_id).await?.ok_or(ApiError::NotFound)?;
    if listing.seller != account {
        return Err(ApiError::NotOwner);
    }
    store.delete_listing(plot_id).await?;
    Ok(event_outcome(
        world.city.city_id,
        plot_id,
        super::model::CityEventKind::PlotUnlisted,
    ))
}

/// Buy a P2P listing.
///
/// # Errors
///
/// `not_for_sale`, `price_changed`, `not_owner` when the buyer is the
/// seller, `insufficient_funds` when the ask does not cover the seller's
/// mortgage, `plot_frozen`.
pub async fn buy_listing<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    buyer: AccountId,
    plot_id: &PlotId,
    max_price: Coins,
    idem: Uuid,
    now: DateTime<Utc>,
) -> Result<Outcome, ApiError> {
    if store.posted(leg(idem, LedgerKind::PlotP2p)).await? {
        return Ok(Outcome::quiet(None, Some(plot_id.clone())));
    }
    let world = load(store, plot_id).await?;
    // Another attempt of this request may have committed while this one
    // waited for the row lock above; its leg is then already in the ledger.
    if store.posted(leg(idem, LedgerKind::PlotP2p)).await? {
        return Ok(Outcome::quiet(None, Some(plot_id.clone())));
    }
    ensure_mutable(world.holding.as_ref())?;
    let holding = world.holding.as_ref().ok_or(ApiError::NotForSale)?;
    if holding.status != PlotStatus::Owned {
        return Err(ApiError::NotForSale);
    }
    let listing = store.listing(plot_id).await?.ok_or(ApiError::NotForSale)?;
    if listing.seller == buyer {
        return Err(ApiError::NotOwner);
    }
    if listing.ask_price > max_price {
        return Err(ApiError::PriceChanged);
    }
    let seller = listing.seller;
    let repay = active_balance(store, seller, plot_id).await?;
    if repay > listing.ask_price {
        return Err(ApiError::InsufficientFunds {
            needed: Some(repay.centi()),
        });
    }
    let tax = pricing.transfer_tax(listing.ask_price)?;
    let lines = rules::p2p_lines(
        buyer,
        seller,
        world.city.city_id,
        listing.ask_price,
        tax,
        repay,
    )
    .map_err(ApiError::internal)?;
    paid!(
        pay(
            store,
            buyer,
            LedgerKind::PlotP2p,
            idem,
            Some(world.city.city_id),
            Some(plot_id),
            json!({
                "kinds": ["plot_p2p", "transfer_tax"],
                "transfer_tax": tax.centi(),
                "mortgage_payment": repay.centi(),
            }),
            &lines,
        ),
        Outcome::quiet(None, Some(plot_id.clone()))
    );
    settle_mortgage(store, seller, plot_id).await?;
    // The money moved above in one ledger transaction. The transfer closes the
    // seller's side: auction, listing, landlord of the live rentals, the
    // seller's home, and the owner (terra-db lifecycle).
    store
        .transfer_plot(plot_id, seller, buyer, listing.ask_price, now)
        .await?;
    Ok(sold(world.city.city_id, plot_id, false))
}

/// Quote a building, including the mortgage offer.
///
/// # Errors
///
/// `not_found`, `public_building`.
pub async fn quote<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    plot_id: &PlotId,
    now: DateTime<Utc>,
) -> Result<QuoteBody, ApiError> {
    let world = load(store, plot_id).await?;
    if is_public(&world.plot) {
        return Err(ApiError::PublicBuilding);
    }
    let acquired = world.holding.as_ref().map(|row| row.acquired_at);
    let value = pricing.value(&world.plot, &world.city, &world.reality)?;
    let priced = pricing.quote(&world.plot, &world.city, &world.reality, acquired, now)?;
    let offer = pricing.mortgage(value, &world.reality)?;
    Ok(QuoteBody {
        buy: priced.buy.centi(),
        sell_back: priced.sell_back.centi(),
        mortgage: MortgageBody {
            max_principal: offer.max_principal.centi(),
            apr: offer.apr,
            payment_per_day: offer.payment_per_day.centi(),
        },
    })
}

/// Open auctions in a bbox.
///
/// # Errors
///
/// [`ApiError`](crate::error::ApiError) from the store.
pub async fn auctions<S: MarketStore>(
    store: &mut S,
    bbox: super::model::BBox,
) -> Result<Vec<AuctionBody>, ApiError> {
    let mut rows = Vec::new();
    for auction in store.auctions_in_bbox(bbox).await? {
        if auction.status != AuctionStatus::Open {
            continue;
        }
        let bids = store.bids(auction.auction_id).await?;
        let top = bids
            .iter()
            .max_by_key(|bid| bid.amount)
            .map(|bid| bid.amount.centi());
        rows.push(AuctionBody {
            auction_id: auction.auction_id.as_uuid(),
            plot_id: auction.plot_id.to_string(),
            kind: auction.kind.as_str().to_owned(),
            min_bid: auction.min_bid.centi(),
            top_bid: top,
            ends_at: auction.ends_at,
            lon: auction.lon,
            lat: auction.lat,
        });
    }
    Ok(rows)
}

/// Escrow a bid and refund the same bidder's previous bid.
///
/// # Errors
///
/// `not_found`, `auction_closed`, `bid_too_low`, `insufficient_funds`,
/// `plot_frozen`.
pub async fn place_bid<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    auction_id: AuctionId,
    amount: Coins,
    idem: Uuid,
    now: DateTime<Utc>,
) -> Result<(BidBody, Outcome), ApiError> {
    if store.posted(leg(idem, LedgerKind::BidEscrow)).await? {
        let body = BidBody {
            auction_id: auction_id.as_uuid(),
            my_bid: amount.centi(),
            top_bid: amount.centi(),
            ends_at: now,
        };
        return Ok((body, Outcome::quiet(None, None)));
    }
    let auction = store.auction(auction_id).await?.ok_or(ApiError::NotFound)?;
    // The auction row is locked now: if another attempt of this request was
    // ahead of us, its escrow is committed and the key is already used.
    if store.posted(leg(idem, LedgerKind::BidEscrow)).await? {
        return Ok((
            BidBody {
                auction_id: auction_id.as_uuid(),
                my_bid: amount.centi(),
                top_bid: amount.centi(),
                ends_at: now,
            },
            Outcome::quiet(None, None),
        ));
    }
    if auction.status != AuctionStatus::Open || auction.ends_at <= now {
        return Err(ApiError::AuctionClosed);
    }
    let world = load(store, &auction.plot_id).await?;
    ensure_mutable(world.holding.as_ref())?;
    // A bankrupt owner may not buy their own fire sale: clearing the arrears
    // is the way out.
    if world
        .holding
        .as_ref()
        .is_some_and(|row| row.status == PlotStatus::Bankrupt && row.owner == Some(account))
    {
        return Err(ApiError::OwnFireSale);
    }
    if amount.centi() <= 0 {
        return Err(ApiError::BidTooLow);
    }
    let bids = store.bids(auction_id).await?;
    let top = bids.iter().max_by_key(|bid| bid.amount).copied();
    let mine = bids.iter().find(|bid| bid.bidder == account).copied();
    let top_amount = top.map(|bid| bid.amount);
    if !pricing.bid_allowed(amount, top_amount, auction.min_bid)? {
        return Err(ApiError::BidTooLow);
    }
    let previous = mine.map_or(Coins::ZERO, |bid| bid.amount);
    let lines = rules::bid_lines(account, amount, previous).map_err(ApiError::internal)?;
    paid!(
        pay(
            store,
            account,
            LedgerKind::BidEscrow,
            idem,
            Some(auction.city_id),
            Some(&auction.plot_id),
            json!({
                "refund": previous.centi(),
            }),
            &lines,
        ),
        (
            BidBody {
                auction_id: auction_id.as_uuid(),
                my_bid: amount.centi(),
                top_bid: amount.centi(),
                ends_at: now,
            },
            Outcome::quiet(None, None),
        )
    );
    store.upsert_bid(auction_id, account, amount, now).await?;
    let outbid = top.and_then(|bid| {
        if bid.bidder != account && amount > bid.amount {
            Some(Outbid {
                account: bid.bidder,
                auction_id,
                plot_id: auction.plot_id.clone(),
                top_bid: amount,
            })
        } else {
            None
        }
    });
    let body = BidBody {
        auction_id: auction_id.as_uuid(),
        my_bid: amount.centi(),
        top_bid: amount.centi(),
        ends_at: auction.ends_at,
    };
    let mut outcome = Outcome::quiet(Some(auction.city_id), Some(auction.plot_id));
    outcome.outbid = outbid;
    Ok((body, outcome))
}

#[allow(clippy::too_many_arguments)] // mirrors the SQL column list
/// Search vacant units. Clusters when the diagonal is over 3 km.
///
/// # Errors
///
/// [`ApiError`](crate::error::ApiError) from the store or the value formula.
pub async fn search<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    bbox: super::model::BBox,
    max_rent: Option<Coins>,
    min_area: Option<f64>,
    near_work: bool,
    now: DateTime<Utc>,
) -> Result<RentalSearch, ApiError> {
    if rules::bbox_diagonal_m(bbox) > CLUSTER_DIAGONAL_M {
        let clusters = cluster_search(store, pricing, bbox, max_rent, min_area, now).await?;
        return Ok(RentalSearch {
            clusters: Some(clusters),
            items: None,
        });
    }
    let items = item_search(
        store, pricing, account, bbox, max_rent, min_area, near_work, now,
    )
    .await?;
    Ok(RentalSearch {
        clusters: None,
        items: Some(items),
    })
}

/// Move the avatar into a unit and pay the first day.
///
/// # Errors
///
/// `not_in_city`, `not_found`, `not_for_sale`, `insufficient_funds`,
/// `plot_frozen`.
#[allow(clippy::too_many_arguments)]
pub async fn rent<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    plot_id: &PlotId,
    rental_id: Option<RentalId>,
    idem: Uuid,
    onboarding: bool,
    now: DateTime<Utc>,
) -> Result<Outcome, ApiError> {
    if store.posted(leg(idem, LedgerKind::Rent)).await? {
        return Ok(Outcome::quiet(None, Some(plot_id.clone())));
    }
    let world = load(store, plot_id).await?;
    // Another attempt of this request may have committed while this one
    // waited for the row lock above; its leg is then already in the ledger.
    if store.posted(leg(idem, LedgerKind::Rent)).await? {
        return Ok(Outcome::quiet(None, Some(plot_id.clone())));
    }
    ensure_mutable(world.holding.as_ref())?;
    let avatar = store.avatar(account).await?.ok_or(ApiError::NotFound)?;
    if !onboarding && avatar.city_id != world.city.city_id {
        return Err(ApiError::NotInCity);
    }
    let unit = match rental_id {
        Some(id) => listed_unit(store, id, plot_id).await?,
        None => npc_unit(store, pricing, &world, now).await?,
    };
    let previous = store
        .rental_for_tenant(account)
        .await?
        .filter(|previous| previous.rental_id != unit.rental_id);
    let lines =
        rules::rent_lines(account, unit.landlord, unit.rent_per_day).map_err(ApiError::internal)?;
    paid!(
        pay(
            store,
            account,
            LedgerKind::Rent,
            idem,
            Some(world.city.city_id),
            Some(plot_id),
            json!({
                "rental_id": unit.rental_id.as_uuid(),
            }),
            &lines,
        ),
        Outcome::quiet(None, Some(plot_id.clone()))
    );
    if let Some(previous) = previous {
        store.end_rental(previous.rental_id, now).await?;
    }
    if rental_id.is_some() {
        store.occupy_rental(unit.rental_id, account, now).await?;
    } else {
        let mut occupied = unit;
        occupied.tenant = Some(account);
        occupied.status = RentalStatus::Occupied;
        store.insert_rental(occupied).await?;
    }
    store
        .set_home(
            account,
            Housing::Renter,
            Some(plot_id.clone()),
            Some((world.plot.lon, world.plot.lat)),
        )
        .await?;
    let mut outcome = event_outcome(
        world.city.city_id,
        plot_id,
        super::model::CityEventKind::Rented,
    );
    outcome.avatar_changed = true;
    Ok(outcome)
}

/// Leave the current rental.
///
/// # Errors
///
/// `not_found` when the avatar is not a tenant.
pub async fn vacate<S: MarketStore>(
    store: &mut S,
    account: AccountId,
    now: DateTime<Utc>,
) -> Result<Outcome, ApiError> {
    let rental = store
        .rental_for_tenant(account)
        .await?
        .ok_or(ApiError::NotFound)?;
    let world = load(store, &rental.plot_id).await?;
    ensure_mutable(world.holding.as_ref())?;
    store.end_rental(rental.rental_id, now).await?;
    store
        .set_home(account, Housing::Homeless, None, None)
        .await?;
    let mut outcome = Outcome::quiet(Some(world.city.city_id), Some(rental.plot_id));
    outcome.avatar_changed = true;
    Ok(outcome)
}

/// List vacant units on an owned building.
///
/// # Errors
///
/// `not_owner`, `validation` when the rent is outside the band or `units`
/// does not fit, `plot_frozen`.
pub async fn list_units<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    plot_id: &PlotId,
    rent_per_day: Coins,
    units: Option<u32>,
    now: DateTime<Utc>,
) -> Result<(ListedUnits, Outcome), ApiError> {
    let world = owned(store, account, plot_id).await?;
    if rent_per_day.centi() <= 0 {
        return Err(field("rent_per_day"));
    }
    let value = pricing.value(&world.plot, &world.city, &world.reality)?;
    let building = pricing.quote(
        &world.plot,
        &world.city,
        &world.reality,
        Some(world.holding.as_ref().map_or(now, |row| row.acquired_at)),
        now,
    )?;
    let _ = value;
    let market = pricing.unit_rent(building.rent_per_day, &world.plot)?;
    if !pricing.rent_allowed(rent_per_day, market)? {
        return Err(field("rent_per_day"));
    }
    let avatar = store.avatar(account).await?;
    let lives_here = avatar.is_some_and(|row| row.home_plot_id.as_ref() == Some(plot_id));
    let existing = store.rentals_for_plot(plot_id).await?;
    let mut used = existing
        .iter()
        .filter(|row| row.status != RentalStatus::Ended)
        .map(|row| row.unit_no)
        .collect::<Vec<_>>();
    if lives_here {
        used.push(1);
    }
    let total = i16_units(pricing.units(&world.plot))?;
    let free: Vec<i16> = (1..=total).filter(|unit| !used.contains(unit)).collect();
    let want = units.unwrap_or(u32_from_usize(free.len()));
    if want == 0 || usize_from_u32(want) > free.len() {
        return Err(field("units"));
    }
    let mut ids = Vec::new();
    for unit_no in free.into_iter().take(usize_from_u32(want)) {
        let id = RentalId::from_uuid(Uuid::now_v7());
        store
            .insert_rental(new_listing(
                id,
                &world,
                account,
                unit_no,
                rent_per_day,
                pricing.unit_area(),
            ))
            .await?;
        ids.push(id.as_uuid());
    }
    let outcome = event_outcome(
        world.city.city_id,
        plot_id,
        super::model::CityEventKind::RentalListed,
    );
    Ok((ListedUnits { rental_ids: ids }, outcome))
}

/// Remove a vacant listing.
///
/// # Errors
///
/// `not_found`, `not_owner`, `validation` when the unit is occupied,
/// `plot_frozen`.
pub async fn delete_rental<S: MarketStore>(
    store: &mut S,
    account: AccountId,
    rental_id: RentalId,
) -> Result<(), ApiError> {
    let rental = store.rental(rental_id).await?.ok_or(ApiError::NotFound)?;
    if rental.landlord != Some(account) {
        return Err(ApiError::NotOwner);
    }
    let world = load(store, &rental.plot_id).await?;
    ensure_mutable(world.holding.as_ref())?;
    if rental.status != RentalStatus::Listed || rental.tenant.is_some() {
        return Err(field("rental_id"));
    }
    store.delete_rental(rental_id).await
}

/// Upgrade condition, style, or one floor.
///
/// # Errors
///
/// `not_owner`, `not_buildable`, `validation`, `insufficient_funds`,
/// `plot_frozen`.
pub async fn upgrade<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    plot_id: &PlotId,
    kind: Upgrade,
    idem: Uuid,
    now: DateTime<Utc>,
) -> Result<Outcome, ApiError> {
    if store.posted(leg(idem, LedgerKind::Upgrade)).await? {
        return Ok(Outcome::quiet(None, Some(plot_id.clone())));
    }
    let world = owned(store, account, plot_id).await?;
    // Another attempt of this request may have committed while this one
    // waited for the row lock above; its leg is then already in the ledger.
    if store.posted(leg(idem, LedgerKind::Upgrade)).await? {
        return Ok(Outcome::quiet(None, Some(plot_id.clone())));
    }
    let holding = world.holding.as_ref().ok_or(ApiError::NotOwner)?;
    let value = pricing.value(&world.plot, &world.city, &world.reality)?;
    let cost = match &kind {
        Upgrade::Condition => pricing.condition_cost(value, holding.condition)?,
        Upgrade::Style(style_id) => {
            if !pricing.style_ok(style_id) {
                return Err(field("style_id"));
            }
            Coins::ZERO
        }
        Upgrade::Floor => {
            if !world.plot.buildable {
                return Err(ApiError::NotBuildable);
            }
            if u32_from_i32(holding.floors_added) >= pricing.floor_cap() {
                return Err(field("floors_added"));
            }
            pricing.floor_cost(value, world.plot.levels)?
        }
    };
    if cost.centi() > 0 {
        let lines = rules::burn_lines(account, cost).map_err(ApiError::internal)?;
        paid!(
            pay(
                store,
                account,
                LedgerKind::Upgrade,
                idem,
                Some(world.city.city_id),
                Some(plot_id),
                json!({
                    "kind": kind.as_str(),
                }),
                &lines,
            ),
            Outcome::quiet(None, Some(plot_id.clone()))
        );
    }
    match kind {
        Upgrade::Condition => store.set_condition(plot_id, 1.0).await?,
        Upgrade::Style(style_id) => {
            store
                .set_style(plot_id, json!({"preset": style_id}))
                .await?;
        }
        Upgrade::Floor => store.add_floor(plot_id).await?,
    }
    let _ = now;
    Ok(Outcome::quiet(
        Some(world.city.city_id),
        Some(plot_id.clone()),
    ))
}

/// Pay an uninsured repair. Insured damage is left for the tick.
///
/// # Errors
///
/// `not_owner`, `insufficient_funds`, `plot_frozen`.
pub async fn repair<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    plot_id: &PlotId,
    idem: Uuid,
    now: DateTime<Utc>,
) -> Result<Outcome, ApiError> {
    if store.posted(leg(idem, LedgerKind::Repair)).await? {
        return Ok(Outcome::quiet(None, Some(plot_id.clone())));
    }
    let world = owned(store, account, plot_id).await?;
    // Another attempt of this request may have committed while this one
    // waited for the row lock above; its leg is then already in the ledger.
    if store.posted(leg(idem, LedgerKind::Repair)).await? {
        return Ok(Outcome::quiet(None, Some(plot_id.clone())));
    }
    let holding = world.holding.as_ref().ok_or(ApiError::NotOwner)?;
    if !holding.insured && holding.damage > 0.0 {
        let value = pricing.value(&world.plot, &world.city, &world.reality)?;
        let cost = pricing.repair(value, holding.damage)?;
        if cost.centi() > 0 {
            let lines = rules::burn_lines(account, cost).map_err(ApiError::internal)?;
            paid!(
                pay(
                    store,
                    account,
                    LedgerKind::Repair,
                    idem,
                    Some(world.city.city_id),
                    Some(plot_id),
                    json!({}),
                    &lines,
                ),
                Outcome::quiet(None, Some(plot_id.clone()))
            );
        }
        store.set_damage(plot_id, 0.0).await?;
    }
    let _ = now;
    Ok(Outcome::quiet(
        Some(world.city.city_id),
        Some(plot_id.clone()),
    ))
}

/// Turn insurance on or off. The premium is charged by the tick.
///
/// # Errors
///
/// `not_owner`, `plot_frozen`.
pub async fn insure<S: MarketStore>(
    store: &mut S,
    account: AccountId,
    plot_id: &PlotId,
    on: bool,
) -> Result<Outcome, ApiError> {
    let world = owned(store, account, plot_id).await?;
    store.set_insured(plot_id, on).await?;
    Ok(Outcome::quiet(
        Some(world.city.city_id),
        Some(plot_id.clone()),
    ))
}

/// Move coins from the wallet into `deposit:`.
///
/// # Errors
///
/// `validation`, `insufficient_funds`.
pub async fn deposit<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    amount: Coins,
    idem: Uuid,
) -> Result<WalletBody, ApiError> {
    move_deposit(store, pricing, account, amount, idem, false).await
}

/// Move coins from `deposit:` back to the wallet.
///
/// # Errors
///
/// `validation`, `insufficient_funds`.
pub async fn withdraw<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    amount: Coins,
    idem: Uuid,
) -> Result<WalletBody, ApiError> {
    move_deposit(store, pricing, account, amount, idem, true).await
}

/// The caller's holdings.
///
/// # Errors
///
/// [`ApiError`](crate::error::ApiError) from the store or the value formula.
pub async fn holdings<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    now: DateTime<Utc>,
) -> Result<Vec<HoldingBody>, ApiError> {
    let mut rows = Vec::new();
    for holding in store.holdings_for(account).await? {
        let world = load(store, &holding.plot_id).await?;
        let value = pricing.value(&world.plot, &world.city, &world.reality)?;
        let _ = now;
        let listing = store.listing(&holding.plot_id).await?;
        let mut units = Vec::new();
        for rental in store.rentals_for_plot(&holding.plot_id).await? {
            if rental.status == RentalStatus::Ended {
                continue;
            }
            units.push(HoldingUnitBody {
                rental_id: rental.rental_id.as_uuid(),
                unit_no: rental.unit_no,
                status: rental.status.as_str().to_owned(),
                tenant_npc: rental.tenant_npc,
                rent_per_day: rental.rent_per_day.centi(),
            });
        }
        rows.push(HoldingBody {
            plot_id: holding.plot_id.to_string(),
            status: holding.status.as_str().to_owned(),
            value: value.centi(),
            condition: holding.condition,
            damage: holding.damage,
            insured: holding.insured,
            tax_arrears: holding.tax_arrears.centi(),
            arrears_since: holding.arrears_since,
            floors_added: holding.floors_added,
            quality_level: holding.quality_level,
            style: holding.style,
            listing: listing.map(|row| AskBody {
                ask_price: row.ask_price.centi(),
            }),
            rentals: units,
        });
    }
    Ok(rows)
}

/// Rentals the caller pays, and rentals they collect.
///
/// # Errors
///
/// [`ApiError`](crate::error::ApiError) from the store.
pub async fn my_rentals<S: MarketStore>(
    store: &mut S,
    account: AccountId,
) -> Result<MyRentals, ApiError> {
    let as_tenant = match store.rental_for_tenant(account).await? {
        Some(rental) => Some(rental_body(store, rental).await?),
        None => None,
    };
    let mut as_landlord = Vec::new();
    for rental in store.landlord_rentals(account).await? {
        as_landlord.push(rental_body(store, rental).await?);
    }
    Ok(MyRentals {
        as_tenant,
        as_landlord,
    })
}

/// The caller's mortgages.
///
/// # Errors
///
/// [`ApiError`](crate::error::ApiError) from the store.
pub async fn mortgages<S: MarketStore>(
    store: &mut S,
    account: AccountId,
) -> Result<Vec<MortgageRowBody>, ApiError> {
    let mut rows = Vec::new();
    for mortgage in store.mortgages_for(account).await? {
        rows.push(MortgageRowBody {
            mortgage_id: mortgage.mortgage_id.as_uuid(),
            plot_id: mortgage.plot_id.to_string(),
            principal: mortgage.principal.centi(),
            balance: mortgage.balance.centi(),
            apr: mortgage.apr,
            payment_per_day: mortgage.payment_per_day.centi(),
            missed_days: mortgage.missed_days,
            status: mortgage.status,
        });
    }
    Ok(rows)
}

/// Up to 50 NPC buildings a player can buy, cheapest first.
///
/// # Errors
///
/// [`ApiError`](crate::error::ApiError) from the store or the value formula.
pub async fn buyable<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    bbox: super::model::BBox,
    max_price: Option<Coins>,
    now: DateTime<Utc>,
) -> Result<Vec<BuyableBody>, ApiError> {
    let plots = store.buyable_plots(bbox, 500).await?;
    let mut cache = HashMap::new();
    let mut rows = Vec::new();
    for plot in plots {
        if is_public(&plot) {
            continue;
        }
        let Some(city_id) = plot.city_id else {
            continue;
        };
        let (city, reality) = cached_city(store, &mut cache, city_id).await?;
        let mut priced = plot;
        priced.distance_to_center_km = distance_km(&priced, &city);
        let quote = pricing.quote(&priced, &city, &reality, None, now)?;
        if max_price.is_some_and(|cap| quote.buy > cap) {
            continue;
        }
        rows.push(BuyableBody {
            plot_id: priced.plot_id.to_string(),
            lon: priced.lon,
            lat: priced.lat,
            buy: quote.buy.centi(),
            area_m2: priced.area_m2,
            kind: priced.kind.as_str().to_owned(),
        });
    }
    rows.sort_by_key(|row| row.buy);
    rows.truncate(rules::BUYABLE_LIMIT);
    Ok(rows)
}

/// Wallet balances for an account.
///
/// # Errors
///
/// [`ApiError`](crate::error::ApiError) from the store.
pub async fn wallet<S: MarketStore>(
    store: &mut S,
    account: AccountId,
) -> Result<WalletBody, ApiError> {
    Ok(WalletBody {
        balance: store.balance(LedgerAccount::Player(account)).await?.centi(),
        escrow: store.balance(LedgerAccount::Escrow(account)).await?.centi(),
        deposit: store
            .balance(LedgerAccount::Deposit(account))
            .await?
            .centi(),
    })
}

/// Which upgrade the caller asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Upgrade {
    /// Restore condition to 1.
    Condition,
    /// Apply a style preset.
    Style(String),
    /// Add one floor.
    Floor,
}

impl Upgrade {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Condition => "condition",
            Self::Style(_) => "style",
            Self::Floor => "floor",
        }
    }
}

struct World {
    plot: PlotSnap,
    holding: Option<Holding>,
    city: CitySnap,
    reality: terra_core::reality::RealitySnapshot,
}

async fn load<S: MarketStore>(store: &mut S, plot_id: &PlotId) -> Result<World, ApiError> {
    let mut plot = store.plot(plot_id).await?.ok_or(ApiError::NotFound)?;
    let holding = store.holding(plot_id).await?;
    if let Some(row) = &holding {
        plot.condition = row.condition;
        plot.damage = row.damage;
        plot.floors_added = row.floors_added;
        plot.quality_level = row.quality_level;
    }
    plot.npc = holding.is_none();
    let city_id = plot.city_id.ok_or(ApiError::NotFound)?;
    let city = store.city(city_id).await?;
    plot.distance_to_center_km = distance_km(&plot, &city);
    let reality = store.reality(&city.country).await?;
    Ok(World {
        plot,
        holding,
        city,
        reality,
    })
}

async fn owned<S: MarketStore>(
    store: &mut S,
    account: AccountId,
    plot_id: &PlotId,
) -> Result<World, ApiError> {
    let world = load(store, plot_id).await?;
    ensure_mutable(world.holding.as_ref())?;
    let holding = world.holding.as_ref().ok_or(ApiError::NotOwner)?;
    if holding.owner != Some(account) || holding.status != PlotStatus::Owned {
        return Err(ApiError::NotOwner);
    }
    Ok(world)
}

fn ensure_mutable(holding: Option<&Holding>) -> Result<(), ApiError> {
    if holding.is_some_and(|row| row.frozen) {
        Err(ApiError::PlotFrozen)
    } else {
        Ok(())
    }
}

fn is_public(plot: &PlotSnap) -> bool {
    plot.kind == PlotKind::Civic || plot.civic_kind.is_some()
}

fn owned_error(holding: &Holding) -> ApiError {
    if holding.frozen {
        return ApiError::PlotFrozen;
    }
    match holding.status {
        PlotStatus::Owned => ApiError::AlreadyOwned,
        PlotStatus::Public => ApiError::PublicBuilding,
        PlotStatus::Bankrupt | PlotStatus::Landmark | PlotStatus::Npc => ApiError::NotForSale,
    }
}

fn distance_km(plot: &PlotSnap, city: &CitySnap) -> f64 {
    rules::haversine_m(plot.lon, plot.lat, city.center_lon, city.center_lat) / 1_000.0
}

#[allow(clippy::too_many_arguments)]
async fn pay<S: MarketStore>(
    store: &mut S,
    _payer: AccountId,
    kind: LedgerKind,
    idem: Uuid,
    city: Option<CityId>,
    plot: Option<&PlotId>,
    meta: Value,
    lines: &[(LedgerAccount, Coins)],
) -> Result<(), ApiError> {
    if !rules::lines_balance(lines) {
        return Err(ApiError::internal("unbalanced ledger lines"));
    }
    for (account, _) in lines {
        if !matches!(
            account,
            LedgerAccount::Player(_) | LedgerAccount::Escrow(_) | LedgerAccount::Deposit(_)
        ) {
            continue;
        }
        let needed = rules::required_balance(lines, *account);
        if needed.centi() == 0 {
            continue;
        }
        let have = store.balance(*account).await?;
        if have < needed {
            return Err(ApiError::InsufficientFunds {
                needed: Some(needed.centi()),
            });
        }
    }
    if store
        .post(kind, leg(idem, kind), city, plot, meta, lines)
        .await?
    {
        Ok(())
    } else {
        Err(ApiError::Replayed)
    }
}

async fn active_balance<S: MarketStore>(
    store: &mut S,
    account: AccountId,
    plot_id: &PlotId,
) -> Result<Coins, ApiError> {
    Ok(store
        .mortgages_for(account)
        .await?
        .into_iter()
        .find(|row| row.plot_id == *plot_id && row.status == "active")
        .map_or(Coins::ZERO, |row| row.balance))
}

async fn settle_mortgage<S: MarketStore>(
    store: &mut S,
    account: AccountId,
    plot_id: &PlotId,
) -> Result<(), ApiError> {
    if let Some(mortgage) = store
        .mortgages_for(account)
        .await?
        .into_iter()
        .find(|row| row.plot_id == *plot_id && row.status == "active")
    {
        store.repay_mortgage(mortgage.mortgage_id).await?;
    }
    Ok(())
}

async fn release_plot<S: MarketStore>(
    store: &mut S,
    plot_id: &PlotId,
    now: DateTime<Utc>,
) -> Result<(), ApiError> {
    // One implementation of "give the plot back": auction, listing, mortgages,
    // rentals, homes, businesses and the holding itself (terra-db lifecycle).
    let tenants = store.release_plot(plot_id, now).await?;
    for tenant in tenants {
        store
            .set_home(tenant, Housing::Homeless, None, None)
            .await?;
    }
    Ok(())
}

async fn listed_unit<S: MarketStore>(
    store: &mut S,
    id: RentalId,
    plot_id: &PlotId,
) -> Result<Rental, ApiError> {
    let rental = store.rental(id).await?.ok_or(ApiError::NotFound)?;
    if rental.plot_id != *plot_id
        || rental.status != RentalStatus::Listed
        || rental.tenant.is_some()
    {
        return Err(ApiError::NotForSale);
    }
    Ok(rental)
}

async fn npc_unit<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    world: &World,
    now: DateTime<Utc>,
) -> Result<Rental, ApiError> {
    if world.plot.kind != PlotKind::Residential && world.plot.kind != PlotKind::Mixed {
        return Err(ApiError::NotForSale);
    }
    if world.holding.is_some() {
        return Err(ApiError::AlreadyOwned);
    }
    let date = rules::local_date(now, &world.city.tz);
    let vacant = pricing.vacant_units(&world.plot, &world.city, date);
    let existing = store.rentals_for_plot(&world.plot.plot_id).await?;
    let taken = existing
        .iter()
        .filter(|row| row.landlord.is_none() && row.status != RentalStatus::Ended)
        .count();
    if taken >= usize_from_u32(vacant) {
        return Err(ApiError::NotForSale);
    }
    let used: Vec<i16> = existing
        .iter()
        .filter(|row| row.status != RentalStatus::Ended)
        .map(|row| row.unit_no)
        .collect();
    let total = i16_units(pricing.units(&world.plot))?;
    let unit_no = (1..=total)
        .find(|unit| !used.contains(unit))
        .ok_or(ApiError::NotForSale)?;
    let quote = pricing.quote(&world.plot, &world.city, &world.reality, None, now)?;
    let rent = pricing.unit_rent(quote.rent_per_day, &world.plot)?;
    Ok(Rental {
        rental_id: RentalId::from_uuid(Uuid::now_v7()),
        plot_id: world.plot.plot_id.clone(),
        city_id: world.city.city_id,
        landlord: None,
        tenant: None,
        tenant_npc: false,
        unit_no,
        rent_per_day: rent,
        area_m2: pricing.unit_area(),
        status: RentalStatus::Occupied,
        failed_days: 0,
        lon: world.plot.lon,
        lat: world.plot.lat,
    })
}

fn new_listing(
    id: RentalId,
    world: &World,
    landlord: AccountId,
    unit_no: i16,
    rent: Coins,
    area: f64,
) -> Rental {
    Rental {
        rental_id: id,
        plot_id: world.plot.plot_id.clone(),
        city_id: world.city.city_id,
        landlord: Some(landlord),
        tenant: None,
        tenant_npc: false,
        unit_no,
        rent_per_day: rent,
        area_m2: area,
        status: RentalStatus::Listed,
        failed_days: 0,
        lon: world.plot.lon,
        lat: world.plot.lat,
    }
}

async fn move_deposit<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    amount: Coins,
    idem: Uuid,
    withdraw: bool,
) -> Result<WalletBody, ApiError> {
    let kind = if withdraw {
        LedgerKind::Withdrawal
    } else {
        LedgerKind::Deposit
    };
    if store.posted(leg(idem, kind)).await? {
        return wallet(store, account).await;
    }
    if amount.centi() <= 0 {
        return Err(field("amount"));
    }
    let lines = rules::deposit_lines(account, amount, withdraw).map_err(ApiError::internal)?;
    paid!(
        pay(store, account, kind, idem, None, None, json!({}), &lines),
        wallet(store, account).await?
    );
    let balance = store.balance(LedgerAccount::Deposit(account)).await?;
    let apr = if let Some(existing) = store.deposit_apr(account).await? {
        existing
    } else {
        let country = store.avatar(account).await?.map(|row| row.city_id);
        let reality = match country {
            Some(city_id) => {
                let city = store.city(city_id).await?;
                store.reality(&city.country).await?
            }
            None => store.reality("HU").await?,
        };
        pricing.deposit_apr(&reality)?
    };
    store.set_deposit(account, balance, apr).await?;
    wallet(store, account).await
}

async fn cluster_search<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    bbox: super::model::BBox,
    max_rent: Option<Coins>,
    min_area: Option<f64>,
    now: DateTime<Utc>,
) -> Result<Vec<ClusterBody>, ApiError> {
    let mut cells: HashMap<(i64, i64), ClusterBody> = HashMap::new();
    for cluster in store
        .clusters_in_bbox(bbox, CLUSTER_GRID_DEG, max_rent, min_area)
        .await?
    {
        add_cluster(
            &mut cells,
            cluster.lon,
            cluster.lat,
            cluster.count,
            cluster.min_rent,
            cluster.max_rent,
        );
    }
    let mut cache = HashMap::new();
    let buildings = store
        .npc_residential(bbox, i64_cap(NPC_BUILDING_CAP))
        .await?;
    for plot in buildings {
        let Some(city_id) = plot.city_id else {
            continue;
        };
        let (city, reality) = cached_city(store, &mut cache, city_id).await?;
        let mut priced = plot;
        priced.distance_to_center_km = distance_km(&priced, &city);
        let date = rules::local_date(now, &city.tz);
        let offer = offered_units(store, pricing, &priced, &city, date).await?;
        if offer == 0 {
            continue;
        }
        let quote = pricing.quote(&priced, &city, &reality, None, now)?;
        let rent = pricing.unit_rent(quote.rent_per_day, &priced)?;
        if max_rent.is_some_and(|cap| rent > cap) {
            continue;
        }
        if min_area.is_some_and(|floor| pricing.unit_area() < floor) {
            continue;
        }
        add_cluster(
            &mut cells,
            priced.lon,
            priced.lat,
            offer,
            rent.centi(),
            rent.centi(),
        );
    }
    let mut rows: Vec<_> = cells.into_values().collect();
    rows.sort_by(|left, right| {
        left.lon
            .total_cmp(&right.lon)
            .then(left.lat.total_cmp(&right.lat))
    });
    Ok(rows)
}

#[allow(clippy::too_many_arguments)] // mirrors the SQL column list
async fn item_search<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    account: AccountId,
    bbox: super::model::BBox,
    max_rent: Option<Coins>,
    min_area: Option<f64>,
    near_work: bool,
    now: DateTime<Utc>,
) -> Result<Vec<RentalItemBody>, ApiError> {
    let mut items = Vec::new();
    for rental in store.listed_in_bbox(bbox, max_rent, min_area).await? {
        items.push(item_from_rental(&rental));
    }
    let mut cache = HashMap::new();
    let mut npc_items = Vec::new();
    for plot in store
        .npc_residential(bbox, i64_cap(NPC_BUILDING_CAP))
        .await?
    {
        let Some(city_id) = plot.city_id else {
            continue;
        };
        let (city, reality) = cached_city(store, &mut cache, city_id).await?;
        let mut priced = plot;
        priced.distance_to_center_km = distance_km(&priced, &city);
        let date = rules::local_date(now, &city.tz);
        let offer = offered_units(store, pricing, &priced, &city, date).await?;
        if offer == 0 {
            continue;
        }
        let quote = pricing.quote(&priced, &city, &reality, None, now)?;
        let rent = pricing.unit_rent(quote.rent_per_day, &priced)?;
        let area = pricing.unit_area();
        if max_rent.is_some_and(|cap| rent > cap) || min_area.is_some_and(|floor| area < floor) {
            continue;
        }
        let existing = store.rentals_for_plot(&priced.plot_id).await?;
        let used: Vec<i16> = existing
            .iter()
            .filter(|row| row.status != RentalStatus::Ended)
            .map(|row| row.unit_no)
            .collect();
        let total = i16_units(pricing.units(&priced))?;
        let mut left = offer;
        for unit_no in 1..=total {
            if left == 0 {
                break;
            }
            if used.contains(&unit_no) {
                continue;
            }
            npc_items.push(RentalItemBody {
                rental_id: None,
                plot_id: priced.plot_id.to_string(),
                unit_no: Some(unit_no),
                lon: priced.lon,
                lat: priced.lat,
                rent_per_day: rent.centi(),
                area_m2: area,
                npc: true,
            });
            left -= 1;
        }
    }
    npc_items.sort_by_key(|item| item.rent_per_day);
    npc_items.truncate(NPC_ITEM_CAP);
    items.extend(npc_items);
    if near_work {
        sort_by_work(store, account, &mut items).await?;
    } else {
        items.sort_by_key(|item| item.rent_per_day);
    }
    Ok(items)
}

async fn offered_units<S: MarketStore, P: Pricing>(
    store: &mut S,
    pricing: &P,
    plot: &PlotSnap,
    city: &CitySnap,
    date: chrono::NaiveDate,
) -> Result<u32, ApiError> {
    let vacant = pricing.vacant_units(plot, city, date);
    let existing = store.rentals_for_plot(&plot.plot_id).await?;
    let taken = existing
        .iter()
        .filter(|row| row.landlord.is_none() && row.status != RentalStatus::Ended)
        .count();
    Ok(vacant.saturating_sub(u32_from_usize(taken)))
}

async fn sort_by_work<S: MarketStore>(
    store: &mut S,
    account: AccountId,
    items: &mut [RentalItemBody],
) -> Result<(), ApiError> {
    let Some(avatar) = store.avatar(account).await? else {
        items.sort_by_key(|item| item.rent_per_day);
        return Ok(());
    };
    let Some(poi) = avatar.workplace_poi_id else {
        items.sort_by_key(|item| item.rent_per_day);
        return Ok(());
    };
    let Some((lon, lat)) = store.poi_lonlat(&poi).await? else {
        items.sort_by_key(|item| item.rent_per_day);
        return Ok(());
    };
    items.sort_by(|left, right| {
        let left_m = rules::haversine_m(left.lon, left.lat, lon, lat);
        let right_m = rules::haversine_m(right.lon, right.lat, lon, lat);
        left_m.total_cmp(&right_m)
    });
    Ok(())
}

async fn cached_city<S: MarketStore>(
    store: &mut S,
    cache: &mut HashMap<i64, (CitySnap, terra_core::reality::RealitySnapshot)>,
    city_id: CityId,
) -> Result<(CitySnap, terra_core::reality::RealitySnapshot), ApiError> {
    if let Some(hit) = cache.get(&city_id.get()) {
        return Ok(hit.clone());
    }
    let city = store.city(city_id).await?;
    let reality = store.reality(&city.country).await?;
    cache.insert(city_id.get(), (city.clone(), reality.clone()));
    Ok((city, reality))
}

fn add_cluster(
    cells: &mut HashMap<(i64, i64), ClusterBody>,
    lon: f64,
    lat: f64,
    count: u32,
    min_rent: i64,
    max_rent: i64,
) {
    let key = (cell_index(lon), cell_index(lat));
    let origin_lon = rules::snap_grid(lon, CLUSTER_GRID_DEG);
    let origin_lat = rules::snap_grid(lat, CLUSTER_GRID_DEG);
    cells
        .entry(key)
        .and_modify(|cell| {
            cell.count = cell.count.saturating_add(count);
            cell.min_rent = cell.min_rent.min(min_rent);
            cell.max_rent = cell.max_rent.max(max_rent);
        })
        .or_insert(ClusterBody {
            lon: origin_lon,
            lat: origin_lat,
            count,
            min_rent,
            max_rent,
        });
}

fn cell_index(coord: f64) -> i64 {
    let scaled = coord / CLUSTER_GRID_DEG;
    if !scaled.is_finite() {
        return 0;
    }
    let floored = scaled.floor();
    if floored >= 9_007_199_254_740_992.0 || floored <= -9_007_199_254_740_992.0 {
        return 0;
    }
    #[allow(clippy::cast_possible_truncation)]
    {
        floored as i64
    }
}

fn item_from_rental(rental: &Rental) -> RentalItemBody {
    RentalItemBody {
        rental_id: Some(rental.rental_id.as_uuid()),
        plot_id: rental.plot_id.to_string(),
        unit_no: Some(rental.unit_no),
        lon: rental.lon,
        lat: rental.lat,
        rent_per_day: rental.rent_per_day.centi(),
        area_m2: rental.area_m2,
        npc: rental.landlord.is_none(),
    }
}

async fn rental_body<S: MarketStore>(
    store: &mut S,
    rental: Rental,
) -> Result<RentalBody, ApiError> {
    let tenant = match rental.tenant {
        Some(account) => store
            .display_name(account)
            .await?
            .map(|display_name| TenantBody { display_name }),
        None => None,
    };
    Ok(RentalBody {
        rental_id: rental.rental_id.as_uuid(),
        plot_id: rental.plot_id.to_string(),
        unit_no: rental.unit_no,
        area_m2: rental.area_m2,
        rent_per_day: rental.rent_per_day.centi(),
        status: rental.status.as_str().to_owned(),
        tenant_npc: rental.tenant_npc,
        tenant,
        failed_days: rental.failed_days,
    })
}

fn sold(city_id: CityId, plot_id: &PlotId, avatar_changed: bool) -> Outcome {
    let mut outcome = event_outcome(city_id, plot_id, super::model::CityEventKind::PlotSold);
    outcome.avatar_changed = avatar_changed;
    outcome
}

fn event_outcome(city_id: CityId, plot_id: &PlotId, event: super::model::CityEventKind) -> Outcome {
    Outcome {
        city_id: Some(city_id),
        plot_id: Some(plot_id.clone()),
        event: Some(event),
        avatar_changed: false,
        holdings_changed: true,
        outbid: None,
    }
}

fn field(name: &str) -> ApiError {
    ApiError::Validation {
        field: name.to_owned(),
    }
}

fn i16_units(units: u32) -> Result<i16, ApiError> {
    i16::try_from(units).map_err(ApiError::internal)
}

fn u32_from_i32(value: i32) -> u32 {
    u32::try_from(value).unwrap_or(0)
}

fn u32_from_usize(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn usize_from_u32(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

fn i64_cap(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[cfg(test)]
#[path = "flow_tests.rs"]
mod flow_tests;
