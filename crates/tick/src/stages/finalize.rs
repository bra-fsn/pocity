//! Writes avatar rows, diary facts, notifications, and the hourly metrics.

use crate::ctx::{CityCtx, Stage};
use crate::store;

/// The `finalize` stage.
pub struct Finalize;

/// Static stage value used by the pipeline.
pub static STAGE: Finalize = Finalize;

impl Stage for Finalize {
    fn name(&self) -> &'static str {
        "finalize"
    }

    fn run<'a>(
        &'a self,
        ctx: &'a mut CityCtx,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut rows = Vec::new();
            for avatar in &ctx.avatars {
                if avatar.suspended || !avatar.dirty {
                    continue;
                }
                rows.push(avatar.clone());
            }
            for avatar in &ctx.departed {
                if !avatar.suspended {
                    rows.push(avatar.clone());
                }
            }
            for avatar in &rows {
                store::write_avatar(&mut ctx.tx, avatar).await?;
            }
            let present = ctx
                .avatars
                .iter()
                .filter(|avatar| !avatar.suspended && avatar.city_id == ctx.city.id)
                .count();
            ctx.metrics.avatars_present = i64::try_from(present).unwrap_or(i64::MAX);
            ctx.metrics.business_count = i64::try_from(
                ctx.businesses
                    .iter()
                    .filter(|business| !business.frozen)
                    .count(),
            )
            .unwrap_or(i64::MAX);
            let metrics = serde_json::to_value(&ctx.metrics)?;
            let city = ctx.city.id.get();
            let hour = ctx.hour.start();
            let day = ctx.local.date;
            store::record_hourly(&mut ctx.tx, city, hour, &metrics).await?;
            store::append_diary(&mut ctx.tx, day, &ctx.diary).await?;
            store::insert_notices(&mut ctx.tx, city, hour, ctx.notify.as_slice()).await?;
            store::drop_if_empty(&mut ctx.tx, city).await?;
            Ok(())
        })
    }
}
