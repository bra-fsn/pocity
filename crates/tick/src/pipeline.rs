//! Fixed stage order.

pub use crate::ctx::Stage;

use crate::ctx::CityCtx;
use crate::stages::{
    auctions, bank, bankruptcy, business, civic, diary, finalize, hazards, indices, needs,
    npc_market, rent, routine_spending, tax, training, travel, wages,
};

/// Stage names, in the order a city-hour runs them.
pub const ORDER: &[&str] = &[
    "indices",
    "travel",
    "training",
    "needs",
    "routine_spending",
    "wages",
    "business",
    "rent",
    "tax",
    "bank",
    "npc_market",
    "auctions",
    "bankruptcy",
    "hazards",
    "civic",
    "diary",
    "finalize",
];

/// The static pipeline. T14 and T16 fill stage bodies; the order stays here.
#[must_use]
pub fn stages() -> &'static [&'static dyn Stage] {
    static STAGES: [&dyn Stage; 17] = [
        &indices::STAGE,
        &travel::STAGE,
        &training::STAGE,
        &needs::STAGE,
        &routine_spending::STAGE,
        &wages::STAGE,
        &business::STAGE,
        &rent::STAGE,
        &tax::STAGE,
        &bank::STAGE,
        &npc_market::STAGE,
        &auctions::STAGE,
        &bankruptcy::STAGE,
        &hazards::STAGE,
        &civic::STAGE,
        &diary::STAGE,
        &finalize::STAGE,
    ];
    &STAGES
}

/// Runs every stage, posting each stage's ledger batch before the next one.
///
/// # Errors
///
/// Returns the first stage or ledger error. The caller rolls the transaction back.
pub async fn run(ctx: &mut CityCtx) -> anyhow::Result<()> {
    for stage in stages() {
        if ctx.claim_lost.load(std::sync::atomic::Ordering::Relaxed) {
            anyhow::bail!("the claim on this city-hour was lost; another worker owns it");
        }
        stage.run(ctx).await?;
        let city = ctx.city.id.get();
        let hour = ctx.hour.start();
        ctx.ledger
            .post(&mut ctx.tx, stage.name(), city, hour)
            .await?;
        if stage.name() == "bank" {
            // `deposits.amount` mirrors the ledger; sync it once interest is posted.
            let touched: Vec<uuid::Uuid> = std::mem::take(&mut ctx.deposit_touched)
                .iter()
                .map(|id| id.as_uuid())
                .collect();
            terra_db::tick_world::sync_deposit_amounts(&mut ctx.tx, &touched).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_order_matches_the_contract() {
        let names: Vec<_> = stages().iter().map(|stage| stage.name()).collect();
        assert_eq!(names, ORDER);
    }
}
