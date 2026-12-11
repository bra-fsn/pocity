//! Fire-sale settlement.
//!
//! v1 has no `city_auction` flow: those rows are left untouched. A fire sale
//! with no bids stays open until bankruptcy demolishes the plot. Ties go to
//! the earliest `placed_at`, then the bidder id.

use futures::future::BoxFuture;
use serde_json::json;
use terra_core::domain::{
    AccountId, AuctionId, AuctionKind, AuctionStatus, LedgerAccount, LedgerKind, PlotStatus,
};

use super::bank::{self, World, hour_end};
use crate::ctx::{CityCtx, Stage};

/// Settles fire sales whose `ends_at` has passed.
pub struct Auctions;

/// Pipeline entry for this stage.
pub static STAGE: Auctions = Auctions;

impl Stage for Auctions {
    fn name(&self) -> &'static str {
        "auctions"
    }

    fn run<'a>(&'a self, ctx: &'a mut CityCtx) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move { bank::run_stage(self.name(), ctx, apply).await })
    }
}

pub(crate) fn apply(world: &mut World) -> anyhow::Result<()> {
    if !world.begin("auctions") {
        return Ok(());
    }
    let end = hour_end(world.hour)?;
    let ids: Vec<AuctionId> = world.auctions.keys().copied().collect();
    for id in ids {
        let Some(auction) = world.auctions.get(&id).cloned() else {
            continue;
        };
        if auction.status != AuctionStatus::Open || auction.kind != AuctionKind::FireSale {
            continue;
        }
        if auction.ends_at > end {
            continue;
        }
        if world
            .holdings
            .get(&auction.plot_id)
            .is_some_and(|holding| holding.frozen)
        {
            continue;
        }
        settle(world, id, &auction)?;
    }
    world.metrics.auctions_open = i64::try_from(
        world
            .auctions
            .values()
            .filter(|auction| auction.status == AuctionStatus::Open)
            .count(),
    )
    .unwrap_or(i64::MAX);
    world.flush("auctions")
}

fn settle(world: &mut World, id: AuctionId, auction: &bank::Auction) -> anyhow::Result<()> {
    let mut bids: Vec<_> = world
        .bids
        .iter()
        .filter(|bid| bid.auction == id)
        .cloned()
        .collect();
    if bids.is_empty() {
        return Ok(());
    }
    let extra = id.to_string();
    let holding = world.holdings.get(&auction.plot_id).cloned();
    let former = holding.as_ref().and_then(|holding| holding.owner);
    let (Some(holding), Some(former)) = (holding, former) else {
        // The plot is gone (released, reset) while bids were open. Nobody can
        // win it: refund every bid and close the auction.
        for bid in &bids {
            refund_covered(world, id, bid)?;
            world.notify(
                bid.bidder,
                "auction_lost",
                json!({"auction_id": id.to_string(), "plot_id": auction.plot_id.to_string()}),
            );
        }
        if let Some(live) = world.auctions.get_mut(&id) {
            live.status = AuctionStatus::Cancelled;
        }
        return Ok(());
    };
    bids.sort_by(|left, right| {
        right
            .amount
            .cmp(&left.amount)
            .then(left.placed_at.cmp(&right.placed_at))
            .then(left.bidder.cmp(&right.bidder))
    });
    // A bid is backed by its bidder's escrow. When the escrow was drawn down
    // since the bid was placed, the bid is void: it cannot win and there is
    // nothing to refund beyond what is left.
    let mut valid = Vec::new();
    for bid in bids {
        let escrow = world.balance(&LedgerAccount::Escrow(bid.bidder));
        if bid.amount <= escrow && bid.bidder != former {
            valid.push(bid);
        } else {
            world.voided.push((id, bid.bidder));
            world.notify(
                bid.bidder,
                "auction_lost",
                json!({"auction_id": id.to_string(), "plot_id": auction.plot_id.to_string()}),
            );
        }
    }
    let Some(winner) = valid.first().cloned() else {
        return Ok(());
    };
    let price = winner.amount;
    let arrears = holding.tax_arrears.max(0);
    let to_treasury = arrears.min(price);
    let to_escrow = price.saturating_sub(to_treasury);
    let pot = LedgerAccount::Escrow(winner.bidder);
    if to_treasury > 0 {
        world.accrue(
            LedgerKind::FireSale,
            &extra,
            pot,
            LedgerAccount::Treasury(world.city_id),
            to_treasury,
        )?;
    }
    if to_escrow > 0 {
        world.accrue(
            LedgerKind::FireSale,
            &extra,
            pot,
            LedgerAccount::Escrow(former),
            to_escrow,
        )?;
    }
    for bid in valid.iter().skip(1) {
        refund(world, id, bid.bidder, bid.amount)?;
    }
    // The owner, mortgages, rentals, home and businesses move in the database
    // through `terra_db::lifecycle::settle_fire_sale_transfer`.
    if let Some(live) = world.holdings.get_mut(&auction.plot_id) {
        live.owner = Some(winner.bidder);
        live.status = PlotStatus::Owned;
        live.tax_arrears = 0;
        live.arrears_since = None;
        live.bankrupt_since = None;
        live.fire_sale_price = None;
    }
    if let Some(live) = world.auctions.get_mut(&id) {
        live.status = AuctionStatus::Settled;
        live.winner = Some(winner.bidder);
        live.winning_bid = Some(price);
    }
    world.notify(
        winner.bidder,
        "auction_won",
        json!({"auction_id": id.to_string(), "plot_id": auction.plot_id.to_string(), "price": price}),
    );
    for bid in valid.iter().skip(1) {
        world.notify(
            bid.bidder,
            "auction_lost",
            json!({"auction_id": id.to_string(), "plot_id": auction.plot_id.to_string()}),
        );
    }
    world.notify(
        former,
        "fire_sale_sold",
        json!({"plot_id": auction.plot_id.to_string(), "price": price, "to_escrow": to_escrow}),
    );
    Ok(())
}

/// Refunds as much of a bid as the bidder's escrow still holds.
/// Refunds what the bidder's escrow still holds of the bid.
fn refund_covered(world: &mut World, id: AuctionId, bid: &bank::Bid) -> anyhow::Result<()> {
    let held = world.balance(&LedgerAccount::Escrow(bid.bidder)).max(0);
    refund(world, id, bid.bidder, bid.amount.min(held))
}

/// One bid refund is one ledger transaction, keyed by auction and bidder, so a
/// refund that cannot be paid (the bidder drew the escrow down meanwhile)
/// does not touch the others. The `<auction>:` prefix is what ties the item
/// to its auction row.
fn refund(
    world: &mut World,
    auction: AuctionId,
    bidder: AccountId,
    amount: i64,
) -> anyhow::Result<()> {
    world.accrue(
        LedgerKind::BidRefund,
        &format!("{auction}:{bidder}"),
        LedgerAccount::Escrow(bidder),
        LedgerAccount::Player(bidder),
        amount,
    )
}
