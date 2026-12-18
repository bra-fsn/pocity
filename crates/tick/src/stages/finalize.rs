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
            let mut moved_elsewhere = std::collections::HashSet::new();
            for avatar in &rows {
                if !store::write_avatar(&mut ctx.tx, avatar).await? {
                    moved_elsewhere.insert(avatar.account_id);
                }
            }
            drop_unapplied_arrivals(&mut ctx.diary, &mut ctx.notify, &moved_elsewhere);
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

/// Removes the "arrived" diary facts and notifications of avatars whose
/// position write was skipped. The api completes a trip at its own arrive
/// time and announces it then; announcing it again from the tick would
/// double it.
pub(crate) fn drop_unapplied_arrivals(
    diary: &mut Vec<(terra_core::domain::AccountId, serde_json::Value)>,
    notify: &mut crate::ctx::NotifyQueue,
    skipped: &std::collections::HashSet<terra_core::domain::AccountId>,
) {
    if skipped.is_empty() {
        return;
    }
    diary.retain(|(account, fact)| !(skipped.contains(account) && fact["k"] == "arrived"));
    notify.retain(|notice| !(skipped.contains(&notice.account) && notice.kind == "arrived"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use terra_core::domain::AccountId;

    #[test]
    fn an_arrival_the_api_already_announced_is_not_announced_again() {
        let (api_done, other) = (AccountId::from_uuid(uuid::Uuid::now_v7()), AccountId::from_uuid(uuid::Uuid::now_v7()));
        let mut diary = vec![
            (api_done, json!({"k": "arrived", "city_id": 1})),
            (api_done, json!({"k": "work"})),
            (other, json!({"k": "arrived", "city_id": 1})),
        ];
        let mut notify = crate::ctx::NotifyQueue::default();
        notify.push((api_done, String::from("arrived"), json!({})));
        notify.push((api_done, String::from("hired"), json!({})));
        notify.push((other, String::from("arrived"), json!({})));
        let skipped = std::collections::HashSet::from([api_done]);
        drop_unapplied_arrivals(&mut diary, &mut notify, &skipped);
        assert_eq!(diary.len(), 2);
        assert!(diary.iter().any(|(a, f)| *a == other && f["k"] == "arrived"));
        assert!(diary.iter().any(|(a, f)| *a == api_done && f["k"] == "work"));
        let kinds: Vec<_> = notify.as_slice().iter().map(|n| (n.account == other, n.kind.as_str())).collect();
        assert_eq!(kinds, vec![(false, "hired"), (true, "arrived")]);
    }
}
