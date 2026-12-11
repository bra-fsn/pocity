//! Aggregated ledger lines for one stage.
//!
//! Stages call [`LedgerBatch::add`]. The pipeline posts every group at the end
//! of the stage: one balanced transaction per `(kind, extra)` pair.
//!
//! Only lines that cannot fail for want of funds belong here (credits from
//! `system:mint`). An obligation a player might not be able to meet is its own
//! item: [`crate::ctx::CityCtx::charge`] for the player stages, and the
//! per-item posting of the `World` stages for the rest. A batch group that
//! does overdraw an account fails the hour; nothing is trimmed.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use terra_core::domain::{Coins, LedgerAccount, LedgerKind};

use crate::ctx::Tx;
use crate::idem::ledger_idem;
use crate::store;

#[derive(Debug, Clone)]
struct Line {
    account: LedgerAccount,
    amount: Coins,
}

/// Lines collected during one stage, grouped by kind and an optional extra key.
#[derive(Debug, Default)]
pub struct LedgerBatch {
    groups: BTreeMap<(LedgerKind, String), Vec<Line>>,
}

impl LedgerBatch {
    /// An empty batch.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one line. Zero amounts are ignored. `extra` splits the idempotency key.
    pub fn add(&mut self, kind: LedgerKind, extra: &str, account: LedgerAccount, amount: Coins) {
        if amount.centi() == 0 {
            return;
        }
        self.groups
            .entry((kind, extra.to_owned()))
            .or_default()
            .push(Line { account, amount });
    }

    /// True when every group sums to zero. An empty batch is balanced.
    #[must_use]
    pub fn is_balanced(&self) -> bool {
        self.groups
            .values()
            .all(|lines| sum_centi(lines) == Some(0))
    }

    /// Posts each group through `game.post_tx` and clears the batch.
    ///
    /// # Errors
    ///
    /// Returns an error when a group does not balance or the database rejects the post.
    pub async fn post(
        &mut self,
        tx: &mut Tx,
        stage: &str,
        city: i64,
        hour: DateTime<Utc>,
    ) -> anyhow::Result<()> {
        let groups = std::mem::take(&mut self.groups);
        for ((kind, extra), lines) in groups {
            let planned = collapse(&lines)?;
            if planned.is_empty() {
                continue;
            }
            if planned.len() < 2 || sum_centi_pairs(&planned) != 0 {
                anyhow::bail!("unbalanced ledger batch for {stage} {kind}");
            }
            let idem = item_key(stage, kind, city, hour, &extra);
            // No capping: a group posts in full or not at all. Only credits
            // from `system:*` accounts are batched (wages, rewards); every
            // charge that a wallet might not cover is posted as its own item
            // (`CityCtx::charge`, or the stage persistence in `bank`).
            store::post_tx(tx, kind, idem, hour, city, &planned)
                .await
                .map_err(|err| anyhow::anyhow!("batched {stage} {kind} post failed: {err}"))?;
        }
        Ok(())
    }
}

/// Idempotency key of one ledger item of a city-hour.
///
/// Interest is paid once per account and hour, whichever city runs first, so
/// its key does not carry the city.
#[must_use]
pub(crate) fn item_key(
    stage: &str,
    kind: LedgerKind,
    city: i64,
    hour: DateTime<Utc>,
    extra: &str,
) -> uuid::Uuid {
    let key_city = if kind == LedgerKind::DepositInterest {
        0
    } else {
        city
    };
    ledger_idem(stage, kind.as_str(), key_city, hour, extra)
}

/// Merges duplicate accounts, drops zero lines and sorts by account text.
/// Fewer than two lines left means the item moves nothing.
pub(crate) fn merged(
    lines: &[(LedgerAccount, Coins)],
) -> anyhow::Result<Vec<(LedgerAccount, Coins)>> {
    let lines: Vec<Line> = lines
        .iter()
        .map(|(account, amount)| Line {
            account: *account,
            amount: *amount,
        })
        .collect();
    collapse(&lines)
}

fn collapse(lines: &[Line]) -> anyhow::Result<Vec<(LedgerAccount, Coins)>> {
    let mut totals: BTreeMap<String, (LedgerAccount, Coins)> = BTreeMap::new();
    for line in lines {
        let key = line.account.to_string();
        if let Some(existing) = totals.get_mut(&key) {
            existing.1 = existing
                .1
                .checked_add(line.amount)
                .map_err(|_| anyhow::anyhow!("ledger line overflow"))?;
        } else {
            totals.insert(key, (line.account, line.amount));
        }
    }
    let mut planned: Vec<_> = totals
        .into_values()
        .filter(|(_, amount)| amount.centi() != 0)
        .collect();
    planned.sort_by_key(|left| left.0.to_string());
    Ok(planned)
}

fn sum_centi(lines: &[Line]) -> Option<i64> {
    let mut total = 0_i64;
    for line in lines {
        total = total.checked_add(line.amount.centi())?;
    }
    Some(total)
}

fn sum_centi_pairs(lines: &[(LedgerAccount, Coins)]) -> i64 {
    lines.iter().map(|(_, amount)| amount.centi()).sum()
}

#[cfg(test)]
mod tests {
    use terra_core::domain::AccountId;
    use uuid::Uuid;

    use super::*;

    #[test]
    fn wages_collapse_to_one_balanced_transaction() {
        let mut batch = LedgerBatch::new();
        let a = AccountId::from_uuid(Uuid::from_u128(1));
        let b = AccountId::from_uuid(Uuid::from_u128(2));
        batch.add(
            LedgerKind::Wage,
            "",
            LedgerAccount::Mint,
            Coins::from_centi(-100),
        );
        batch.add(
            LedgerKind::Wage,
            "",
            LedgerAccount::Player(a),
            Coins::from_centi(40),
        );
        batch.add(
            LedgerKind::Wage,
            "",
            LedgerAccount::Player(a),
            Coins::from_centi(20),
        );
        batch.add(
            LedgerKind::Wage,
            "",
            LedgerAccount::Player(b),
            Coins::from_centi(40),
        );
        assert!(batch.is_balanced());
        let lines = batch.groups.values().next().expect("group");
        let planned = collapse(lines).expect("collapse");
        assert_eq!(planned.len(), 3);
        assert_eq!(sum_centi_pairs(&planned), 0);
        assert_eq!(
            planned[2].0,
            LedgerAccount::Mint,
            "sorted by display key: player:* before system:mint"
        );
    }
}
