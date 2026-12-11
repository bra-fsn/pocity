//! Hazard damage for player holdings and player-business plots.
//!
//! NPC plots are skipped in v1. Their value is computed, and a damage factor
//! would need a per-event table this stage does not store. A radius of 0
//! (drought) deals no building damage. Insured repairs mint and burn the
//! same amount, so the coin supply does not change.

use std::collections::BTreeSet;

use futures::future::BoxFuture;
use serde_json::json;
use terra_core::cel::Ctx;
use terra_core::domain::{LedgerAccount, LedgerKind, PlotId};

use super::bank::{self, World, eval_num, scale, unit_hash};
use crate::ctx::{CityCtx, Stage};

/// Applies unprocessed hazard footprints.
pub struct Hazards;

/// Pipeline entry for this stage.
pub static STAGE: Hazards = Hazards;

impl Stage for Hazards {
    fn name(&self) -> &'static str {
        "hazards"
    }

    fn run<'a>(&'a self, ctx: &'a mut CityCtx) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move { bank::run_stage(self.name(), ctx, apply).await })
    }
}

pub(crate) fn apply(world: &mut World) -> anyhow::Result<()> {
    if !world.begin("hazards") {
        return Ok(());
    }
    let events: Vec<String> = world
        .hazards
        .iter()
        .filter(|hazard| !hazard.processed)
        .map(|hazard| hazard.event_id.clone())
        .collect();
    for event_id in events {
        apply_event(world, &event_id)?;
        if let Some(hazard) = world
            .hazards
            .iter_mut()
            .find(|hazard| hazard.event_id == event_id)
        {
            hazard.processed = true;
        }
    }
    world.flush("hazards")
}

fn apply_event(world: &mut World, event_id: &str) -> anyhow::Result<()> {
    let Some(hazard) = world
        .hazards
        .iter()
        .find(|hazard| hazard.event_id == event_id)
        .cloned()
    else {
        return Ok(());
    };
    let radii = world.config.bundle().hazards.radius_km;
    if !radii.damages_buildings(hazard.kind) {
        return Ok(());
    }
    let radius = radii.get(hazard.kind);
    let mut plots: BTreeSet<PlotId> = world
        .exposures
        .iter()
        .filter(|hit| hit.event_id == event_id)
        .map(|hit| hit.plot_id.clone())
        .collect();
    for biz in world.businesses.values() {
        if world
            .exposures
            .iter()
            .any(|hit| hit.event_id == event_id && hit.plot_id == biz.plot_id)
        {
            plots.insert(biz.plot_id.clone());
        }
    }
    for plot_id in plots {
        if world
            .holdings
            .get(&plot_id)
            .is_some_and(|holding| holding.frozen)
        {
            continue;
        }
        let distance = world
            .exposures
            .iter()
            .find(|hit| hit.event_id == event_id && hit.plot_id == plot_id)
            .map_or(0.0, |hit| hit.distance_km);
        let Some(rolled) = damage_roll(world, &hazard, distance, radius, &plot_id)? else {
            continue;
        };
        apply_damage(world, event_id, &plot_id, rolled, hazard.kind.as_str())?;
    }
    let people: Vec<_> = world
        .avatar_hazards
        .iter()
        .filter(|hit| hit.event_id == event_id)
        .map(|hit| hit.account)
        .collect();
    for account in people {
        world.fact(account, json!({"k": "hazard", "event_id": event_id}));
    }
    Ok(())
}

fn damage_roll(
    world: &World,
    hazard: &bank::Hazard,
    distance_km: f64,
    radius: f64,
    plot_id: &PlotId,
) -> anyhow::Result<Option<f64>> {
    let ctx = Ctx::new()
        .obj("hazard", |row| {
            row.num("severity", hazard.severity.clamp(0.0, 1.0))
                .num("distance_km", distance_km.max(0.0))
        })
        .num("radius", radius);
    let probability = eval_num(world.config.damage_probability(), &ctx)?.clamp(0.0, 1.0);
    let roll = unit_hash(&[hazard.event_id.as_str(), plot_id.as_str()]);
    if roll >= probability {
        return Ok(None);
    }
    let amount = eval_num(world.config.damage_amount(), &ctx)?.clamp(0.0, 1.0);
    Ok(Some(amount))
}

fn apply_damage(
    world: &mut World,
    event_id: &str,
    plot_id: &PlotId,
    amount: f64,
    _kind: &str,
) -> anyhow::Result<()> {
    let Some(holding) = world.holdings.get(plot_id).cloned() else {
        return Ok(());
    };
    let damage = (holding.damage + amount).clamp(0.0, 1.0);
    if let Some(live) = world.holdings.get_mut(plot_id) {
        live.damage = damage;
    }
    let repair = scale(
        holding.value_centi,
        damage * world.config.bundle().hazards.insurance.repair_cost_ratio,
    )?;
    if holding.insured {
        if repair > 0 {
            world.accrue(
                LedgerKind::InsurancePayout,
                &format!("{event_id}:{plot_id}"),
                LedgerAccount::Mint,
                LedgerAccount::Burn,
                repair,
            )?;
        }
        if let Some(live) = world.holdings.get_mut(plot_id) {
            live.damage = 0.0;
        }
        world.metrics.repairs = world.metrics.repairs.saturating_add(repair);
        return Ok(());
    }
    if let Some(owner) = holding.owner {
        world.notify(
            owner,
            "hazard_damage",
            json!({
                "event_id": event_id,
                "plot_id": plot_id.to_string(),
                "damage": damage,
                "insured": false,
                "repair_cost": repair
            }),
        );
    }
    Ok(())
}
