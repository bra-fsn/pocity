//! One hour of need decay. Sleep restores rest from housing.

use crate::ctx::{CityCtx, Stage};

/// The `needs` stage.
pub struct Needs;

/// Static stage value used by the pipeline.
pub static STAGE: Needs = Needs;

impl Stage for Needs {
    fn name(&self) -> &'static str {
        "needs"
    }

    fn run<'a>(
        &'a self,
        ctx: &'a mut CityCtx,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let config = std::sync::Arc::clone(&ctx.config);
            let window = config.bundle().needs.sleep.hours;
            let asleep = crate::rules::hour_in_window(ctx.local.hour, window);
            for avatar in &mut ctx.avatars {
                if avatar.skips_life() {
                    continue;
                }
                avatar.needs = terra_core::economy::needs::decay(
                    avatar.needs,
                    1.0,
                    asleep,
                    avatar.housing,
                    &config.bundle().needs,
                );
                avatar.dirty = true;
            }
            Ok(())
        })
    }
}
