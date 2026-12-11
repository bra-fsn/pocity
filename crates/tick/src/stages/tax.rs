//! Property tax, upkeep, condition decay, insurance, and treasury spending.
//!
//! Frozen holdings are left unchanged. Property upkeep is burned here, once
//! per local day. The business stage does not burn it again.
//!
//! The treasury spends the balance above seven times today's property-tax
//! inflow. A day with no inflow spends nothing. Budget effects are recorded
//! on `city_state.budget_effects`; routine spending does not read them yet.

use futures::future::BoxFuture;
use serde_json::json;
use terra_core::cel::Ctx;
use terra_core::domain::{LedgerAccount, LedgerKind, PlotId, PlotStatus};

use super::bank::{self, World, add_days, coins_of, eval_num, scale, widen_i64};
use crate::ctx::{CityCtx, Stage};

/// Local-midnight holding charges.
pub struct Tax;

/// Pipeline entry for this stage.
pub static STAGE: Tax = Tax;

impl Stage for Tax {
    fn name(&self) -> &'static str {
        "tax"
    }

    fn run<'a>(&'a self, ctx: &'a mut CityCtx) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move { bank::run_stage(self.name(), ctx, apply).await })
    }
}

pub(crate) fn apply(world: &mut World) -> anyhow::Result<()> {
    if !world.begin("tax") {
        return Ok(());
    }
    if !world.daily {
        return world.flush("tax");
    }
    let ids: Vec<PlotId> = world.holdings.keys().cloned().collect();
    let mut collected = 0i64;
    let mut upkeep_paid = 0i64;
    for id in ids {
        let (tax, upkeep) = charge_plot(world, &id)?;
        collected += tax;
        upkeep_paid += upkeep;
    }
    spend_treasury(world, collected)?;
    world.metrics.taxes_collected = world.metrics.taxes_collected.saturating_add(collected);
    world.metrics.upkeep = world.metrics.upkeep.saturating_add(upkeep_paid);
    world.flush("tax")
}

fn charge_plot(world: &mut World, id: &PlotId) -> anyhow::Result<(i64, i64)> {
    let Some(holding) = world.holdings.get(id).cloned() else {
        return Ok((0, 0));
    };
    if holding.frozen || holding.status == PlotStatus::Landmark {
        return Ok((0, 0));
    }
    let Some(owner) = holding.owner else {
        return Ok((0, 0));
    };
    decay(world, id);
    if holding.status != PlotStatus::Owned && holding.status != PlotStatus::Bankrupt {
        return Ok((0, 0));
    }
    let extra = id.to_string();
    let from = LedgerAccount::Player(owner);
    let tax_due = if holding.status == PlotStatus::Owned {
        scale(holding.value_centi, world.property_tax_rate / 365.0)?
    } else {
        0
    };
    let paid_tax = if tax_due > 0 {
        let unpaid = world.pay_partial(
            LedgerKind::PropertyTax,
            &extra,
            from,
            LedgerAccount::Treasury(world.city_id),
            tax_due,
        )?;
        if unpaid > 0 {
            note_arrears(world, id, unpaid)?;
        }
        tax_due - unpaid
    } else {
        0
    };
    let upkeep_due = if holding.status == PlotStatus::Owned {
        scale(
            holding.value_centi,
            world.config.bundle().economy.upkeep_per_year_of_value / 365.0,
        )?
    } else {
        0
    };
    let paid_upkeep = if upkeep_due > 0 {
        let unpaid = world.pay_partial(
            LedgerKind::Upkeep,
            &extra,
            from,
            LedgerAccount::Burn,
            upkeep_due,
        )?;
        upkeep_due - unpaid
    } else {
        0
    };
    if holding.insured {
        charge_insurance(world, id, owner, holding.value_centi)?;
    }
    Ok((paid_tax, paid_upkeep))
}

fn decay(world: &mut World, id: &PlotId) {
    let decay = world.config.bundle().economy.condition_decay_per_day;
    if let Some(holding) = world.holdings.get_mut(id) {
        holding.condition = (holding.condition - decay).clamp(0.0, 1.0);
    }
}

fn note_arrears(world: &mut World, id: &PlotId, unpaid: i64) -> anyhow::Result<()> {
    let since = world
        .holdings
        .get(id)
        .and_then(|holding| holding.arrears_since)
        .unwrap_or(world.hour);
    if let Some(holding) = world.holdings.get_mut(id) {
        holding.tax_arrears = holding.tax_arrears.saturating_add(unpaid);
        if holding.arrears_since.is_none() {
            holding.arrears_since = Some(since);
        }
    }
    let grace = world.config.bundle().economy.bankruptcy.grace_days;
    let until = add_days(since, grace)?;
    let Some(owner) = world.holdings.get(id).and_then(|holding| holding.owner) else {
        return Ok(());
    };
    world.notify(
        owner,
        "tax_arrears",
        json!({
            "plot_id": id.to_string(),
            "amount": world.holdings.get(id).map_or(unpaid, |row| row.tax_arrears),
            "grace_until": until.to_rfc3339()
        }),
    );
    Ok(())
}

fn charge_insurance(
    world: &mut World,
    id: &PlotId,
    owner: terra_core::domain::AccountId,
    value_centi: i64,
) -> anyhow::Result<()> {
    let expected: f64 = world.reality.hazard_rates.values().copied().sum();
    let annual = eval_num(
        world.config.insurance_premium(),
        &Ctx::new()
            .num("value", widen_i64(value_centi) / 100.0)
            .num("expected_rate", expected),
    )?;
    let premium = coins_of(annual / 365.0)?;
    let from = LedgerAccount::Player(owner);
    if premium > 0 && world.can_debit(&from, premium) {
        world.accrue(
            LedgerKind::InsurancePremium,
            id.as_ref(),
            from,
            LedgerAccount::Burn,
            premium,
        )?;
        return Ok(());
    }
    if let Some(holding) = world.holdings.get_mut(id) {
        holding.insured = false;
    }
    world.notify(
        owner,
        "insurance_lapsed",
        json!({"plot_id": id.to_string()}),
    );
    Ok(())
}

fn spend_treasury(world: &mut World, collected: i64) -> anyhow::Result<()> {
    if collected <= 0 {
        record_effects(world, 0);
        return Ok(());
    }
    let reserve = collected.saturating_mul(7);
    let treasury = LedgerAccount::Treasury(world.city_id);
    let balance = world.balance(&treasury);
    let spend = balance.saturating_sub(reserve).max(0);
    if spend > 0 {
        world.accrue(
            LedgerKind::CitySpend,
            "budget",
            treasury,
            LedgerAccount::Burn,
            spend,
        )?;
    }
    record_effects(world, spend);
    Ok(())
}

/// v1 records multipliers only. Routine spending does not apply them yet.
fn record_effects(world: &mut World, spent: i64) {
    let parks = world.budget_parks.max(0.0);
    let roads = world.budget_roads.max(0.0);
    let buses = world.budget_buses.max(0.0);
    world.budget_effects = json!({
        "parks": parks,
        "roads": roads,
        "buses": buses,
        "spent_centi": spent,
        "fun_bonus": parks * 5.0,
        "travel_time_mult": (1.0 - 0.05 * roads).clamp(0.8, 1.0),
        "bus_fare_mult": (1.0 - 0.05 * buses).clamp(0.8, 1.0)
    });
}
