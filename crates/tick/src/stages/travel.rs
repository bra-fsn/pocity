//! Arrivals. Travellers still in transit skip every later stage.

use crate::ctx::{CityCtx, Stage};
use crate::store;
use chrono::{DateTime, Utc};
use serde_json::json;

/// The `travel` stage.
pub struct Travel;

/// Static stage value used by the pipeline.
pub static STAGE: Travel = Travel;

impl Stage for Travel {
    fn name(&self) -> &'static str {
        "travel"
    }

    fn run<'a>(
        &'a self,
        ctx: &'a mut CityCtx,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let end = ctx
                .hour
                .end()
                .ok_or_else(|| anyhow::anyhow!("game hour has no end"))?;
            let mut arrived_at = Vec::new();
            for (index, avatar) in ctx.avatars.iter().enumerate() {
                if avatar.suspended {
                    continue;
                }
                match &avatar.travel {
                    Some(travel) if travel.arrive <= end => arrived_at.push(index),
                    Some(_) | None => {}
                }
            }
            for index in arrived_at.into_iter().rev() {
                arrive(ctx, index, end).await?;
            }
            for avatar in &mut ctx.avatars {
                if avatar.suspended {
                    continue;
                }
                if avatar.travel.is_some() {
                    avatar.in_transit = true;
                }
            }
            Ok(())
        })
    }
}

async fn arrive(ctx: &mut CityCtx, index: usize, _end: DateTime<Utc>) -> anyhow::Result<()> {
    let (travel, account) = {
        let avatar = ctx
            .avatars
            .get(index)
            .ok_or_else(|| anyhow::anyhow!("avatar index missing"))?;
        let Some(travel) = avatar.travel.clone() else {
            return Ok(());
        };
        (travel, avatar.account_id)
    };
    let Some((lon, lat)) = store::city_centre(&mut ctx.tx, travel.to_city.get()).await? else {
        tracing::warn!(
            city_id = travel.to_city.get(),
            "arrival city is not in the registry"
        );
        return Ok(());
    };
    let property = ctx
        .config
        .bundle()
        .economy
        .default_taxes
        .property_rate_per_year;
    let sales = ctx.config.bundle().economy.default_taxes.sales_rate;
    let inactivity =
        i16::try_from(ctx.config.bundle().civic.levers.inactivity_n.default).unwrap_or(5);
    let vacancy = ctx.config.bundle().housing.vacancy.base_rate;
    store::ensure_state(
        &mut ctx.tx,
        travel.to_city.get(),
        property,
        sales,
        inactivity,
        vacancy,
    )
    .await?;
    store::mark_active(&mut ctx.tx, travel.to_city.get()).await?;
    let avatar = &mut ctx.avatars[index];
    avatar.city_id = travel.to_city;
    avatar.lon = lon;
    avatar.lat = lat;
    avatar.travel = None;
    avatar.in_transit = false;
    avatar.dirty = true;
    avatar.activity_kind = None;
    avatar.activity_place = None;
    ctx.push_notify(
        account,
        "arrived",
        json!({ "city_id": travel.to_city.get() }),
    );
    ctx.push_diary(
        account,
        json!({ "k": "arrived", "city_id": travel.to_city.get() }),
    );
    let departed = ctx.avatars.remove(index);
    ctx.departed.push(departed);
    Ok(())
}
