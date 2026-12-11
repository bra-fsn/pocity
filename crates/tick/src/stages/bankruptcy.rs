//! Tax-arrears bankruptcy.
//!
//! Day 0 with arrears stays owned. After `grace_days` the plot is bankrupt
//! and a fire sale opens for `fire_sale_days`. After `reset_after_days` in
//! bankrupt status with no buyer, the game buys it at the fire-sale price
//! and deletes the holding. Arrears the owner can afford are paid first.

use futures::future::BoxFuture;
use serde_json::json;
use terra_core::domain::{
    AuctionId, AuctionKind, AuctionStatus, BusinessStatus, LedgerAccount, LedgerKind, PlotId,
    PlotStatus,
};
use uuid::Uuid;

use super::bank::{self, Auction, TICK_NS, World, add_days, scale};
use crate::ctx::{CityCtx, Stage};

/// Bankruptcy transitions at local midnight.
pub struct Bankruptcy;

/// Pipeline entry for this stage.
pub static STAGE: Bankruptcy = Bankruptcy;

impl Stage for Bankruptcy {
    fn name(&self) -> &'static str {
        "bankruptcy"
    }

    fn run<'a>(&'a self, ctx: &'a mut CityCtx) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move { bank::run_stage(self.name(), ctx, apply).await })
    }
}

pub(crate) fn apply(world: &mut World) -> anyhow::Result<()> {
    if !world.begin("bankruptcy") {
        return Ok(());
    }
    if !world.daily {
        return world.flush("bankruptcy");
    }
    let ids: Vec<PlotId> = world.holdings.keys().cloned().collect();
    for id in &ids {
        pay_down_arrears(world, id)?;
    }
    let ids: Vec<PlotId> = world.holdings.keys().cloned().collect();
    for id in ids {
        step(world, &id)?;
    }
    world.metrics.bankrupt_plots = i64::try_from(
        world
            .holdings
            .values()
            .filter(|holding| holding.status == PlotStatus::Bankrupt)
            .count(),
    )
    .unwrap_or(i64::MAX);
    world.flush("bankruptcy")
}

fn pay_down_arrears(world: &mut World, id: &PlotId) -> anyhow::Result<()> {
    let Some(holding) = world.holdings.get(id).cloned() else {
        return Ok(());
    };
    if holding.frozen || holding.tax_arrears <= 0 {
        return Ok(());
    }
    let Some(owner) = holding.owner else {
        return Ok(());
    };
    let from = LedgerAccount::Player(owner);
    let unpaid = world.pay_partial(
        LedgerKind::PropertyTax,
        &format!("arrears:{id}"),
        from,
        LedgerAccount::Treasury(world.city_id),
        holding.tax_arrears,
    )?;
    let paid = holding.tax_arrears - unpaid;
    if let Some(live) = world.holdings.get_mut(id) {
        live.tax_arrears = unpaid;
        if unpaid == 0 {
            live.arrears_since = None;
        }
    }
    if paid > 0 {
        world.metrics.taxes_collected = world.metrics.taxes_collected.saturating_add(paid);
    }
    Ok(())
}

fn step(world: &mut World, id: &PlotId) -> anyhow::Result<()> {
    let Some(holding) = world.holdings.get(id).cloned() else {
        return Ok(());
    };
    if holding.frozen {
        return Ok(());
    }
    let rules = &world.config.bundle().economy.bankruptcy;
    if holding.status == PlotStatus::Bankrupt {
        if let Some(since) = holding.bankrupt_since {
            let due = add_days(since, rules.reset_after_days)?;
            if world.hour >= due {
                demolish(world, id)?;
            }
        }
        return Ok(());
    }
    if holding.status != PlotStatus::Owned || holding.tax_arrears <= 0 {
        return Ok(());
    }
    let Some(since) = holding.arrears_since else {
        return Ok(());
    };
    let due = add_days(since, rules.grace_days)?;
    if world.hour >= due {
        go_bankrupt(world, id)?;
    }
    Ok(())
}

fn go_bankrupt(world: &mut World, id: &PlotId) -> anyhow::Result<()> {
    let Some(holding) = world.holdings.get(id).cloned() else {
        return Ok(());
    };
    let ratio = world.config.bundle().economy.bankruptcy.fire_sale_ratio;
    let price = holding
        .fire_sale_price
        .unwrap_or(scale(holding.value_centi, ratio)?);
    let days = world.config.bundle().economy.auction.fire_sale_days;
    let ends = add_days(world.hour, days)?;
    let auction_id = AuctionId::from_uuid(Uuid::new_v5(
        &TICK_NS,
        format!("fire_sale:{id}:{}", world.hour.to_rfc3339()).as_bytes(),
    ));
    if let Some(live) = world.holdings.get_mut(id) {
        live.status = PlotStatus::Bankrupt;
        live.bankrupt_since = Some(world.hour);
        live.fire_sale_price = Some(price);
    }
    let already = world
        .auctions
        .values()
        .any(|auction| auction.plot_id == *id && auction.status == AuctionStatus::Open);
    if !already {
        let auction = Auction {
            id: auction_id,
            plot_id: id.clone(),
            kind: AuctionKind::FireSale,
            min_bid: price,
            ends_at: ends,
            status: AuctionStatus::Open,
            winner: None,
            winning_bid: None,
        };
        world.auctions.insert(auction_id, auction.clone());
        world.opened.push(auction);
    }
    let closing: Vec<_> = world
        .businesses
        .values()
        .filter(|biz| biz.plot_id == *id && biz.status == BusinessStatus::Open)
        .map(|biz| biz.id)
        .collect();
    for business in closing {
        if let Some(live) = world.businesses.get_mut(&business) {
            live.status = BusinessStatus::Closed;
        }
    }
    if let Some(owner) = holding.owner {
        world.notify(
            owner,
            "bankrupt",
            json!({"plot_id": id.to_string(), "fire_sale_price": price}),
        );
    }
    world.event(
        "bankrupt",
        Some(id.to_string()),
        None,
        json!({"fire_sale_price": price}),
    );
    Ok(())
}

fn demolish(world: &mut World, id: &PlotId) -> anyhow::Result<()> {
    let Some(holding) = world.holdings.get(id).cloned() else {
        return Ok(());
    };
    let price = holding.fire_sale_price.unwrap_or(0).max(0);
    let arrears = holding.tax_arrears.max(0);
    let to_treasury = arrears.min(price);
    let to_escrow = price.saturating_sub(to_treasury);
    let extra = id.to_string();
    if let Some(owner) = holding.owner {
        if to_escrow > 0 {
            world.accrue(
                LedgerKind::FireSale,
                &extra,
                LedgerAccount::Mint,
                LedgerAccount::Escrow(owner),
                to_escrow,
            )?;
        }
        if to_treasury > 0 {
            world.accrue(
                LedgerKind::FireSale,
                &extra,
                LedgerAccount::Mint,
                LedgerAccount::Treasury(world.city_id),
                to_treasury,
            )?;
        }
        world.notify(
            owner,
            "demolished",
            json!({"plot_id": id.to_string(), "price": price, "to_escrow": to_escrow}),
        );
    }
    world.holdings.remove(id);
    world.removed.push(id.clone());
    let open: Vec<_> = world
        .auctions
        .values()
        .filter(|auction| auction.plot_id == *id && auction.status == AuctionStatus::Open)
        .map(|auction| auction.id)
        .collect();
    for auction_id in open {
        if let Some(live) = world.auctions.get_mut(&auction_id) {
            live.status = AuctionStatus::Cancelled;
        }
    }
    Ok(())
}
