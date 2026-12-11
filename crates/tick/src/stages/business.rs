//! Hourly demand, revenue, and costs for player businesses.
//!
//! v1 distance is each competitor's distance to the city centre, not to a
//! demand-weighted centre. NPC plot businesses are the `npc_competitors`
//! list. Player-avatar visits already counted by routine spending are
//! subtracted from category demand, because avatars are part of the population.

use anyhow::Context;
use futures::future::BoxFuture;
use serde_json::json;
use terra_core::cel::Ctx;
use terra_core::domain::{BusinessCategory, BusinessId, BusinessStatus, LedgerAccount, LedgerKind};
use terra_core::economy::demand;

use super::bank::{
    self, World, coins_of, distance_m, eval_num, is_open, price_mult, round_i32, scale,
};
use crate::ctx::{CityCtx, Stage};

/// Allocates NPC customers and settles player-business hours.
pub struct Business;

/// Pipeline entry for this stage.
pub static STAGE: Business = Business;

impl Stage for Business {
    fn name(&self) -> &'static str {
        "business"
    }

    fn run<'a>(&'a self, ctx: &'a mut CityCtx) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move { bank::run_stage(self.name(), ctx, apply).await })
    }
}

pub(crate) fn apply(world: &mut World) -> anyhow::Result<()> {
    if !world.begin("business") {
        return Ok(());
    }
    let categories = open_categories(world);
    let open_count = world
        .businesses
        .values()
        .filter(|biz| biz.status == BusinessStatus::Open)
        .count();
    let mut profit_total = 0i64;
    let mut npc_revenue = 0i64;
    for category in categories {
        let outcome = run_category(world, category)?;
        profit_total = profit_total.saturating_add(outcome.profit);
        npc_revenue = npc_revenue.saturating_add(outcome.npc_revenue);
    }
    world.metrics.business_count = i64::try_from(open_count).unwrap_or(i64::MAX);
    world.metrics.business_profit_total = profit_total;
    world.metrics.npc_spend_at_players = world
        .metrics
        .npc_spend_at_players
        .saturating_add(npc_revenue);
    world.flush("business")
}

struct Outcome {
    profit: i64,
    npc_revenue: i64,
}

fn open_categories(world: &World) -> Vec<BusinessCategory> {
    let mut set = std::collections::BTreeSet::<BusinessCategory>::new();
    for biz in world.businesses.values() {
        if biz.status == BusinessStatus::Open {
            set.insert(biz.category);
        }
    }
    for category in world.npcs.keys() {
        set.insert(*category);
    }
    set.into_iter().collect()
}

fn run_category(world: &mut World, category: BusinessCategory) -> anyhow::Result<Outcome> {
    let Some(def) = world
        .config
        .bundle()
        .businesses
        .categories
        .get(category.as_str())
        .cloned()
    else {
        return Ok(Outcome {
            profit: 0,
            npc_revenue: 0,
        });
    };
    let profile = def
        .hour_profile
        .get(usize::from(world.local_hour))
        .copied()
        .unwrap_or(0.0);
    let weather_factor = demand::weather_factor(
        &def.weather_mult,
        &world.weather,
        world.config.bundle().features.flags.weather_demand,
    );
    let share = category_share(world, category);
    let demand = eval_num(
        world.config.demand(),
        &Ctx::new()
            .obj("city", |city| city.num("population", world.population))
            .obj_map("reality", world.reality.cel_map())
            .obj("category", |cat| cat.num("base_ticket", def.base_ticket))
            .num("share", share)
            .num("hour_profile", profile)
            .num("weather_factor", weather_factor),
    )
    .context("category demand")?;
    let visits = f64::from(world.avatar_visits.get(&category).copied().unwrap_or(0));
    let npc_demand = (demand - visits).max(0.0);

    let ids: Vec<BusinessId> = world
        .businesses
        .values()
        .filter(|biz| biz.category == category && biz.status == BusinessStatus::Open)
        .filter(|biz| is_open(world, biz.hours, world.local_hour))
        .map(|biz| biz.id)
        .collect();

    let mut slots: Vec<Slot> = Vec::new();
    let mut player_capacity = 0.0;
    for id in &ids {
        let Some(biz) = world.businesses.get(id) else {
            continue;
        };
        let capacity = biz.area_m2.max(0.0) * def.capacity_per_m2_per_hour;
        player_capacity += capacity;
        let distance = distance_m(biz.lon, biz.lat, world.centre_lon, world.centre_lat);
        slots.push(Slot {
            business: Some(*id),
            capacity,
            quality: biz.quality,
            price_mult: price_mult(world, biz.price),
            distance_m: distance,
            regular_share: regular_share(biz.regulars, capacity),
        });
    }
    let slack = world.config.bundle().businesses.npc_filler.slack;
    let npc_cap_total = npc_capacity(npc_demand, player_capacity, slack);
    if let Some(npcs) = world.npcs.get(&category).cloned() {
        let physical: f64 = npcs.iter().map(|npc| npc.capacity.max(0.0)).sum();
        let npc_count = u32::try_from(npcs.len()).unwrap_or(u32::MAX).max(1);
        for npc in npcs {
            let share_cap = if physical > 0.0 {
                npc_cap_total * npc.capacity.max(0.0) / physical
            } else {
                npc_cap_total / f64::from(npc_count)
            };
            let quality = if npc.quality > 0.0 {
                npc.quality
            } else {
                world.config.bundle().businesses.npc_filler.npc_quality
            };
            slots.push(Slot {
                business: None,
                capacity: share_cap,
                quality,
                price_mult: 1.0,
                distance_m: distance_m(npc.lon, npc.lat, world.centre_lon, world.centre_lat),
                regular_share: 0.0,
            });
        }
    }

    let weights = slot_weights(world, &slots)?;
    let pairs: Vec<(f64, f64)> = weights
        .iter()
        .zip(&slots)
        .map(|(weight, slot)| (*weight, slot.capacity))
        .collect();
    let alloc = split_demand(npc_demand, &pairs);

    let mut outcome = Outcome {
        profit: 0,
        npc_revenue: 0,
    };
    for (slot, customers) in slots.iter().zip(alloc) {
        let Some(id) = slot.business else {
            continue;
        };
        let part = settle_business(world, id, customers, slot.capacity, &def)?;
        outcome.profit = outcome.profit.saturating_add(part.0);
        outcome.npc_revenue = outcome.npc_revenue.saturating_add(part.1);
    }
    Ok(outcome)
}

struct Slot {
    business: Option<BusinessId>,
    capacity: f64,
    quality: f64,
    price_mult: f64,
    distance_m: f64,
    regular_share: f64,
}

fn regular_share(regulars: u32, capacity: f64) -> f64 {
    if capacity <= 0.0 {
        return 0.0;
    }
    f64::from(regulars) / capacity
}

/// NPC filler capacity: `max(0, demand * (1 + slack) - player_capacity)`.
pub(crate) fn npc_capacity(demand: f64, player_capacity: f64, slack: f64) -> f64 {
    (demand.max(0.0) * (1.0 + slack) - player_capacity.max(0.0)).max(0.0)
}

/// Splits `demand` by weight, caps each share, then redistributes overflow once.
pub(crate) fn split_demand(demand: f64, items: &[(f64, f64)]) -> Vec<f64> {
    let mut out = vec![0.0; items.len()];
    if demand <= 0.0 || items.is_empty() {
        return out;
    }
    let weight: f64 = items.iter().map(|(w, _)| w.max(0.0)).sum();
    if weight <= 0.0 {
        return out;
    }
    let mut overflow = 0.0;
    let mut room = vec![0.0; items.len()];
    for (index, (w, cap)) in items.iter().enumerate() {
        let raw = demand * w.max(0.0) / weight;
        let give = raw.min(cap.max(0.0));
        out[index] = give;
        overflow += raw - give;
        room[index] = cap.max(0.0) - give;
    }
    if overflow > 1e-9 {
        let room_sum: f64 = room.iter().copied().sum();
        if room_sum > 0.0 {
            for index in 0..items.len() {
                let extra = (overflow * room[index] / room_sum).min(room[index]);
                out[index] += extra;
            }
        }
    }
    out
}

fn slot_weights(world: &World, slots: &[Slot]) -> anyhow::Result<Vec<f64>> {
    let mut weights = Vec::with_capacity(slots.len());
    for slot in slots {
        let weight = eval_num(
            world.config.attractiveness(),
            &Ctx::new().obj("business", |biz| {
                biz.num("quality", slot.quality.max(0.0))
                    .num("price_mult", slot.price_mult.max(0.01))
                    .num("distance_m", slot.distance_m.max(0.0))
                    .num("regular_share", slot.regular_share.max(0.0))
            }),
        )
        .context("attractiveness")?;
        weights.push(weight.max(0.0));
    }
    Ok(weights)
}

fn category_share(world: &World, category: BusinessCategory) -> f64 {
    let Some(shares) = world
        .config
        .bundle()
        .businesses
        .share_of_coicop
        .get(category.as_str())
    else {
        return 0.0;
    };
    shares
        .iter()
        .map(|(code, frac)| {
            frac * world
                .reality
                .coicop_shares
                .get(code)
                .copied()
                .unwrap_or(0.0)
        })
        .sum()
}

fn settle_business(
    world: &mut World,
    id: BusinessId,
    npc_customers: f64,
    capacity: f64,
    def: &terra_core::config::Category,
) -> anyhow::Result<(i64, i64)> {
    let Some(biz) = world.businesses.get(&id).cloned() else {
        return Ok((0, 0));
    };
    let hired = world
        .avatars
        .values()
        .filter(|avatar| avatar.workplace == Some(id))
        .count();
    let npc_staff = i64::from(biz.staff) - i64::try_from(hired).unwrap_or(0);
    let npc_staff = npc_staff.max(0);
    let quality = business_quality(
        world,
        &biz,
        capacity,
        npc_staff + i64::try_from(hired).unwrap_or(0),
    )?;
    if let Some(live) = world.businesses.get_mut(&id) {
        live.quality = quality;
    }
    let npc_n = round_i32(npc_customers).min(round_i32(capacity));
    let player_n =
        i32::try_from(world.player_customers.get(&id).copied().unwrap_or(0)).unwrap_or(i32::MAX);
    let ticket = def.base_ticket * price_mult(world, biz.price) * world.price_index;
    let npc_rev = coins_of(ticket * f64::from(npc_n.max(0)))?;
    let player_rev = world.player_spend.get(&id).copied().unwrap_or(0).max(0);
    let estimated_player = coins_of(ticket * f64::from(player_n.max(0)))?;
    let player_rev = if player_rev > 0 {
        player_rev
    } else {
        estimated_player
    };
    let total_rev = npc_rev.saturating_add(player_rev);
    if npc_rev > 0 {
        world.accrue(
            LedgerKind::NpcSaleRevenue,
            &id.to_string(),
            LedgerAccount::Mint,
            LedgerAccount::Player(biz.owner),
            npc_rev,
        )?;
    }
    let stock = scale(total_rev, def.stock_ratio)?;
    let wage = staff_wage_centi(world, npc_staff)?;
    let tax = scale(total_rev, world.sales_tax_rate)?;
    let owner = LedgerAccount::Player(biz.owner);
    let extra = id.to_string();
    let mut unpaid = 0i64;
    unpaid += world.pay_partial(
        LedgerKind::StockCost,
        &extra,
        owner,
        LedgerAccount::Burn,
        stock,
    )?;
    unpaid += world.pay_partial(
        LedgerKind::StaffWage,
        &extra,
        owner,
        LedgerAccount::Burn,
        wage,
    )?;
    unpaid += world.pay_partial(
        LedgerKind::SalesTax,
        &extra,
        owner,
        LedgerAccount::Treasury(world.city_id),
        tax,
    )?;
    let costs = stock.saturating_add(wage).saturating_add(tax);
    let profit = total_rev.saturating_sub(costs);
    world.hourly.push(bank::HourRow {
        business: id,
        hour: world.hour,
        customers: npc_n.saturating_add(player_n),
        revenue: total_rev,
        costs,
    });
    record_profit(biz.category, profit);
    maybe_hint(world, &biz, capacity, unpaid)?;
    Ok((profit, npc_rev))
}

fn business_quality(
    world: &World,
    biz: &bank::Biz,
    capacity: f64,
    staff: i64,
) -> anyhow::Result<f64> {
    let condition = world
        .holdings
        .get(&biz.plot_id)
        .map_or(1.0, |holding| holding.condition);
    let quality = eval_num(
        world.config.quality(),
        &Ctx::new()
            .obj("business", |row| {
                row.num("staff", f64_staff(staff))
                    .num("capacity", capacity.max(0.0))
            })
            .obj("plot", |plot| {
                plot.num("condition", condition.clamp(0.0, 1.0))
            }),
    )
    .context("quality")?;
    Ok(quality.clamp(0.0, 1.0))
}

fn f64_staff(staff: i64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    {
        staff.max(0) as f64
    }
}

fn staff_wage_centi(world: &World, npc_staff: i64) -> anyhow::Result<i64> {
    if npc_staff <= 0 {
        return Ok(0);
    }
    let bundle = world.config.bundle();
    let professions = &bundle.professions;
    let fallback = &bundle.businesses.staff_wage_profession_fallback;
    let major = professions
        .list
        .iter()
        .find(|row| row.id == *fallback)
        .map_or("5", |row| row.major.as_str());
    let hourly = world
        .reality
        .wages_ppp_per_hour
        .get(major)
        .copied()
        .unwrap_or(world.reality.min_wage_ppp_per_hour);
    let coins = hourly * professions.seniority.junior.mult * world.wage_index;
    let per = coins_of(coins)?;
    per.checked_mul(npc_staff).context("staff wage overflow")
}

fn record_profit(category: BusinessCategory, profit: i64) {
    #[allow(clippy::cast_precision_loss)]
    let value = profit as f64;
    metrics::histogram!("terra_business_profit_centi", "category" => category.as_str())
        .record(value);
}

fn maybe_hint(
    world: &mut World,
    biz: &bank::Biz,
    capacity: f64,
    unpaid: i64,
) -> anyhow::Result<()> {
    if biz.last_hint_day == Some(world.local_date) {
        return Ok(());
    }
    if unpaid > 0 {
        world.notify(
            biz.owner,
            "business_hint",
            json!({
                "business_id": biz.id.to_string(),
                "hint_key": "biz.hint.cash",
                "params": {"unpaid": unpaid}
            }),
        );
        if let Some(live) = world.businesses.get_mut(&biz.id) {
            live.last_hint_day = Some(world.local_date);
        }
        return Ok(());
    }
    let staff = f64_staff(i64::from(biz.staff));
    for hint in world.config.hints() {
        let hits = hint
            .when_expr
            .eval_bool(&Ctx::new().obj("business", |row| {
                row.num("capacity", capacity.max(0.0))
                    .num("staff", staff)
                    .num("quality", biz.quality)
            }))
            .context("business hint")?;
        if hits {
            world.notify(
                biz.owner,
                "business_hint",
                json!({
                    "business_id": biz.id.to_string(),
                    "hint_key": hint.key,
                    "params": {}
                }),
            );
            if let Some(live) = world.businesses.get_mut(&biz.id) {
                live.last_hint_day = Some(world.local_date);
            }
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::split_demand;

    #[test]
    fn allocation_respects_capacity_and_redistributes_once() {
        let got = split_demand(10.0, &[(1.0, 1.0), (1.0, 100.0)]);
        assert!((got[0] - 1.0).abs() < 1e-9);
        assert!((got[1] - 9.0).abs() < 1e-9);
        let capped = split_demand(5.0, &[(1.0, 1.0), (1.0, 1.0)]);
        assert!(capped.iter().sum::<f64>() < 5.0 + 1e-9);
        assert!(capped.iter().all(|value| *value <= 1.0 + 1e-9));
    }
}
