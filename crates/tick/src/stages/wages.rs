//! Wages for avatars who are at work, and part-time pay for trainees.

use serde_json::json;
use terra_core::domain::{Coins, LedgerAccount, LedgerKind, Seniority};

use crate::ctx::{BusinessRow, Charged, CityCtx, Stage};
use crate::rules;
use terra_core::economy::{business, wages};

/// The `wages` stage.
pub struct Wages;

/// Static stage value used by the pipeline.
pub static STAGE: Wages = Wages;

impl Stage for Wages {
    fn name(&self) -> &'static str {
        "wages"
    }

    fn run<'a>(
        &'a self,
        ctx: &'a mut CityCtx,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let count = ctx.avatars.len();
            for index in 0..count {
                if ctx.avatars[index].skips_life() {
                    continue;
                }
                pay_one(ctx, index).await?;
            }
            Ok(())
        })
    }
}

async fn pay_one(ctx: &mut CityCtx, index: usize) -> anyhow::Result<()> {
    let training = ctx.avatars[index].training.clone();
    let graduated = ctx.avatars[index].just_graduated;
    let at_work = ctx.avatars[index].activity_kind == Some(terra_core::domain::ActivityKind::Work);
    if !at_work {
        return Ok(());
    }
    if training.is_some() || graduated {
        let profession = training
            .as_ref()
            .map_or(ctx.avatars[index].profession.as_str(), |row| {
                row.profession.as_str()
            })
            .to_owned();
        let amount = part_time(ctx, index, &profession)?;
        mint_wage(ctx, index, amount)?;
        return Ok(());
    }
    if let Some(business_id) = ctx.avatars[index].workplace_business_id {
        let Some(business) = ctx
            .businesses
            .iter()
            .find(|row| row.business_id == business_id)
            .cloned()
        else {
            return Ok(());
        };
        if business.frozen || ctx.holding_frozen(&business.plot_id) {
            return Ok(());
        }
        if !business::is_open(
            business.hours,
            ctx.local.hour,
            &ctx.config.bundle().businesses,
        ) {
            return Ok(());
        }
        pay_employer(ctx, index, &business).await?;
        return Ok(());
    }
    if ctx.avatars[index].workplace_poi_id.is_none() {
        return Ok(());
    }
    if !rules::in_work_hours(
        ctx.local.hour,
        ctx.local.weekday,
        ctx.local.is_holiday,
        &ctx.config,
    ) {
        return Ok(());
    }
    let amount = formulated_wage(
        ctx,
        index,
        &ctx.avatars[index].profession.clone(),
        ctx.avatars[index].seniority,
    )?;
    mint_wage(ctx, index, amount)?;
    record_hour(ctx, index);
    Ok(())
}

fn formulated_wage(
    ctx: &CityCtx,
    index: usize,
    profession: &str,
    seniority: Seniority,
) -> anyhow::Result<Coins> {
    let productivity = rules::productivity(
        ctx.avatars[index].needs,
        ctx.avatars[index].housing,
        &ctx.config,
    )?;
    Ok(rules::hourly_wage(
        profession,
        seniority,
        &ctx.reality,
        ctx.city.wage_index,
        productivity,
        &ctx.config,
    )?)
}

fn part_time(ctx: &CityCtx, index: usize, profession: &str) -> anyhow::Result<Coins> {
    let wage = formulated_wage(ctx, index, profession, Seniority::Junior)?;
    let mult = ctx.config.bundle().professions.training.part_time_wage_mult;
    Ok(wage.checked_mul_f64(mult)?)
}

fn mint_wage(ctx: &mut CityCtx, index: usize, amount: Coins) -> anyhow::Result<()> {
    if amount.centi() <= 0 {
        return Ok(());
    }
    let account = ctx.avatars[index].account_id;
    let debit = Coins::from_centi(
        amount
            .centi()
            .checked_neg()
            .ok_or_else(|| anyhow::anyhow!("wage overflow"))?,
    );
    ctx.ledger
        .add(LedgerKind::Wage, "", LedgerAccount::Mint, debit);
    ctx.ledger
        .add(LedgerKind::Wage, "", LedgerAccount::Player(account), amount);
    ctx.credit_wallet(account, amount);
    ctx.metrics.wages_paid = ctx.metrics.wages_paid.saturating_add(amount.centi());
    Ok(())
}

async fn pay_employer(
    ctx: &mut CityCtx,
    index: usize,
    business: &BusinessRow,
) -> anyhow::Result<()> {
    let Some(override_centi) = ctx.avatars[index].wage_override else {
        let amount = formulated_wage(
            ctx,
            index,
            &ctx.avatars[index].profession.clone(),
            ctx.avatars[index].seniority,
        )?;
        mint_wage(ctx, index, amount)?;
        record_hour(ctx, index);
        return Ok(());
    };
    let amount = Coins::from_centi(override_centi);
    let owner = business.owner;
    let employee = ctx.avatars[index].account_id;
    // The owner's wage is one item: it posts in full or the wage goes unpaid
    // (the unpaid-wage path of plan 16). The balance is the database's, read
    // by the post itself.
    let paid = if override_centi <= 0 {
        false
    } else {
        let debit = Coins::from_centi(
            override_centi
                .checked_neg()
                .ok_or_else(|| anyhow::anyhow!("wage overflow"))?,
        );
        let lines = [
            (LedgerAccount::Player(owner), debit),
            (LedgerAccount::Player(employee), amount),
        ];
        match ctx
            .charge(
                "wages",
                LedgerKind::StaffWage,
                &employee.to_string(),
                &lines,
            )
            .await?
        {
            Charged::Paid => true,
            Charged::Declined => false,
            Charged::Skipped => anyhow::bail!("staff wage of {employee} hit a lock conflict"),
        }
    };
    if !paid {
        let hour = ctx.hour.start();
        ctx.push_notify(
            employee,
            "wage_unpaid",
            json!({ "business_id": business.business_id.as_uuid(), "hour": hour }),
        );
        ctx.push_notify(
            owner,
            "business_hint",
            json!({
                "business_id": business.business_id.as_uuid(),
                "hint_key": "biz.hint.wage_unpaid",
                "params": {},
            }),
        );
        return Ok(());
    }
    ctx.metrics.wages_paid = ctx.metrics.wages_paid.saturating_add(amount.centi());
    record_hour(ctx, index);
    Ok(())
}

fn record_hour(ctx: &mut CityCtx, index: usize) {
    let avatar = &mut ctx.avatars[index];
    avatar.hours_worked = avatar.hours_worked.saturating_add(1);
    let hours = u32::try_from(avatar.hours_worked).unwrap_or(0);
    let next = wages::seniority_for_hours(hours, &ctx.config.bundle().professions);
    if next == avatar.seniority {
        avatar.dirty = true;
    } else {
        avatar.seniority = next;
        let account = avatar.account_id;
        let seniority = next.as_str();
        ctx.push_notify(account, "level_up", json!({ "seniority": seniority }));
    }
    ctx.avatars[index].dirty = true;
}
