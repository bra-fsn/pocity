//! Rent at local midnight, NPC tenant fill, and eviction.
//!
//! An NPC tenant's stay is `30 + hash(rental_id) % 151` days from
//! `started_on`, so the date does not need its own column.

use futures::future::BoxFuture;
use serde_json::json;
use terra_core::cel::Ctx;
use terra_core::domain::{AccountId, Housing, LedgerAccount, LedgerKind, RentalId, RentalStatus};

use super::bank::{self, World, eval_num, stay_days, unit_hash, widen_i64};
use crate::ctx::{CityCtx, Stage};

/// Collects rent and fills vacant player listings.
pub struct Rent;

/// Pipeline entry for this stage.
pub static STAGE: Rent = Rent;

impl Stage for Rent {
    fn name(&self) -> &'static str {
        "rent"
    }

    fn run<'a>(&'a self, ctx: &'a mut CityCtx) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move { bank::run_stage(self.name(), ctx, apply).await })
    }
}

pub(crate) fn apply(world: &mut World) -> anyhow::Result<()> {
    if !world.begin("rent") {
        return Ok(());
    }
    if !world.daily {
        return world.flush("rent");
    }
    let ids: Vec<RentalId> = world.rentals.keys().copied().collect();
    let mut paid = 0i64;
    for id in ids {
        if npc_leave(world, id)? {
            continue;
        }
        paid += collect(world, id)?;
        try_fill(world, id)?;
    }
    world.metrics.rent_paid = world.metrics.rent_paid.saturating_add(paid);
    world.metrics.listings = i64::try_from(
        world
            .rentals
            .values()
            .filter(|rental| rental.status == RentalStatus::Listed)
            .count(),
    )
    .unwrap_or(i64::MAX);
    world.flush("rent")
}

fn npc_leave(world: &mut World, id: RentalId) -> anyhow::Result<bool> {
    let Some(rental) = world.rentals.get(&id).cloned() else {
        return Ok(false);
    };
    if !rental.tenant_npc || rental.status != RentalStatus::Occupied {
        return Ok(false);
    }
    let Some(started) = rental.started_on else {
        return Ok(false);
    };
    let leave_on = started
        .checked_add_signed(
            chrono::TimeDelta::try_days(stay_days(&id.to_string()))
                .ok_or_else(|| anyhow::anyhow!("day span"))?,
        )
        .ok_or_else(|| anyhow::anyhow!("rental leave date"))?;
    if world.local_date < leave_on {
        return Ok(false);
    }
    if let Some(live) = world.rentals.get_mut(&id) {
        live.tenant_npc = false;
        live.tenant = None;
        live.status = RentalStatus::Listed;
        live.failed_days = 0;
    }
    Ok(true)
}

fn collect(world: &mut World, id: RentalId) -> anyhow::Result<i64> {
    let Some(rental) = world.rentals.get(&id).cloned() else {
        return Ok(0);
    };
    if rental.status != RentalStatus::Occupied || rental.rent_per_day <= 0 {
        return Ok(0);
    }
    let extra = id.to_string();
    if rental.tenant_npc {
        let Some(landlord) = rental.landlord else {
            return Ok(0);
        };
        world.accrue(
            LedgerKind::Rent,
            &extra,
            LedgerAccount::Mint,
            LedgerAccount::Player(landlord),
            rental.rent_per_day,
        )?;
        if let Some(live) = world.rentals.get_mut(&id) {
            live.failed_days = 0;
        }
        return Ok(rental.rent_per_day);
    }
    let Some(tenant) = rental.tenant else {
        return Ok(0);
    };
    let dest = rental
        .landlord
        .map_or(LedgerAccount::Burn, LedgerAccount::Player);
    let from = LedgerAccount::Player(tenant);
    if world.can_debit(&from, rental.rent_per_day) {
        world.accrue(LedgerKind::Rent, &extra, from, dest, rental.rent_per_day)?;
        if let Some(live) = world.rentals.get_mut(&id) {
            live.failed_days = 0;
        }
        return Ok(rental.rent_per_day);
    }
    let failed = rental.failed_days.saturating_add(1);
    if let Some(live) = world.rentals.get_mut(&id) {
        live.failed_days = failed;
    }
    world.notify(
        tenant,
        "rent_due_failed",
        json!({"rental_id": id.to_string(), "amount": rental.rent_per_day}),
    );
    let limit = world.config.bundle().housing.max_failed_rent_days;
    if u32::try_from(failed).unwrap_or(u32::MAX) >= limit {
        evict(world, id, tenant, &rental.plot_id);
    }
    Ok(0)
}

fn evict(world: &mut World, id: RentalId, tenant: AccountId, plot: &terra_core::domain::PlotId) {
    if let Some(live) = world.rentals.get_mut(&id) {
        live.status = RentalStatus::Ended;
        live.tenant = None;
        live.tenant_npc = false;
    }
    if let Some(avatar) = world.avatars.get_mut(&tenant) {
        avatar.housing = Housing::Homeless;
        avatar.home_plot = None;
    }
    world.fact(
        tenant,
        json!({"k": "evicted", "rental_id": id.to_string(), "plot_id": plot.to_string()}),
    );
    world.notify(
        tenant,
        "evicted",
        json!({"rental_id": id.to_string(), "plot_id": plot.to_string()}),
    );
}

fn try_fill(world: &mut World, id: RentalId) -> anyhow::Result<()> {
    let Some(rental) = world.rentals.get(&id).cloned() else {
        return Ok(());
    };
    if rental.status != RentalStatus::Listed || rental.landlord.is_none() || rental.tenant_npc {
        return Ok(());
    }
    let asked = coins_f64(rental.rent_per_day);
    let market = if rental.market_rent > 0 {
        coins_f64(rental.market_rent)
    } else {
        asked
    };
    let probability = eval_num(
        world.config.npc_tenant_fill(),
        &Ctx::new()
            .num("market_rent", market)
            .num("asked_rent", asked),
    )?;
    let roll = unit_hash(&[&id.to_string(), &world.local_date.to_string()]);
    if roll >= probability.clamp(0.0, 1.0) {
        return Ok(());
    }
    if let Some(live) = world.rentals.get_mut(&id) {
        live.tenant_npc = true;
        live.tenant = None;
        live.status = RentalStatus::Occupied;
        live.failed_days = 0;
        live.started_on = Some(world.local_date);
    }
    if let Some(landlord) = rental.landlord {
        world.notify(
            landlord,
            "tenant_found",
            json!({"rental_id": id.to_string(), "rent_per_day": rental.rent_per_day}),
        );
    }
    Ok(())
}

fn coins_f64(centi: i64) -> f64 {
    widen_i64(centi) / 100.0
}

/// Fill roll for tests that need a rental id which succeeds on `date`.
#[cfg(test)]
pub(crate) fn fill_roll(id: RentalId, date: chrono::NaiveDate) -> f64 {
    unit_hash(&[&id.to_string(), &date.to_string()])
}
