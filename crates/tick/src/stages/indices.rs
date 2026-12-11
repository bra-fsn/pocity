//! Price and wage indexes for one hour.

use crate::ctx::{CityCtx, Stage};
use crate::store;
use terra_core::economy::indices::{self as core_indices, advance_indices};

/// The `indices` stage.
pub struct Indices;

/// Static stage value used by the pipeline.
pub static STAGE: Indices = Indices;

impl Stage for Indices {
    fn name(&self) -> &'static str {
        "indices"
    }

    fn run<'a>(
        &'a self,
        ctx: &'a mut CityCtx,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            // The glide state is not stored, so each hour starts settled on the
            // snapshot rates: the level compounds by one hour of the annual rate.
            let mut start =
                core_indices::Indices::start(ctx.reality.cpi_rate, ctx.reality.wage_growth_rate);
            start.price_index = ctx.city.price_index;
            start.wage_index = ctx.city.wage_index;
            let next = advance_indices(start, &ctx.reality, 1);
            let (price, wage) = (next.price_index, next.wage_index);
            let city = ctx.city.id.get();
            store::set_indices(&mut ctx.tx, city, price, wage).await?;
            ctx.city.price_index = price;
            ctx.city.wage_index = wage;
            ctx.metrics.price_index = price;
            ctx.metrics.wage_index = wage;
            Ok(())
        })
    }
}
