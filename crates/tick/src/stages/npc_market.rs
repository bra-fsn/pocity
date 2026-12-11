//! Vacancy smoothing at local midnight.
//!
//! `target = base_rate * (1 - player_occupancy)`, then
//! `rate += 0.1 * (target - rate)`. High player occupancy pulls the city
//! vacancy down. With no player listings the target is the base rate.

use futures::future::BoxFuture;
use terra_core::domain::RentalStatus;

use super::bank::{self, World};
use crate::ctx::{CityCtx, Stage};

/// Updates `city_state.vacancy_rate`.
pub struct NpcMarket;

/// Pipeline entry for this stage.
pub static STAGE: NpcMarket = NpcMarket;

impl Stage for NpcMarket {
    fn name(&self) -> &'static str {
        "npc_market"
    }

    fn run<'a>(&'a self, ctx: &'a mut CityCtx) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move { bank::run_stage(self.name(), ctx, apply).await })
    }
}

pub(crate) fn apply(world: &mut World) -> anyhow::Result<()> {
    if !world.begin("npc_market") {
        return Ok(());
    }
    if world.daily {
        let player: Vec<_> = world
            .rentals
            .values()
            .filter(|rental| rental.landlord.is_some() && rental.status != RentalStatus::Ended)
            .collect();
        let total = player.len();
        let occupied = player
            .iter()
            .filter(|rental| rental.status == RentalStatus::Occupied)
            .count();
        let occupancy = if total == 0 {
            0.0
        } else {
            let occupied_n = u32::try_from(occupied).unwrap_or(u32::MAX);
            let total_n = u32::try_from(total).unwrap_or(u32::MAX).max(1);
            f64::from(occupied_n) / f64::from(total_n)
        };
        let base = world.config.bundle().housing.vacancy.base_rate;
        let target = (base * (1.0 - occupancy)).clamp(0.0, 1.0);
        world.vacancy_rate =
            (world.vacancy_rate + 0.1 * (target - world.vacancy_rate)).clamp(0.0, 1.0);
    }
    world.metrics.vacancy_rate = world.vacancy_rate;
    world.flush("npc_market")
}
