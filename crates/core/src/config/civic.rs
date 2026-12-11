//! `civic.yaml`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::common::MonthDay;

/// Council size, elections, and lever bounds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CivicConfig {
    /// Informational file version.
    pub version: u32,
    /// Council size from the member count.
    ///
    /// Variables: [`COUNCIL_SIZE_VARS`](crate::cel::COUNCIL_SIZE_VARS).
    pub council_size_expr: String,
    /// Below this, the city stays an NPC council.
    pub min_members_for_player_council: u32,
    /// Election calendar and phase lengths.
    pub election: ElectionRules,
    /// How long a proposal stays open, and the pass ratio.
    pub proposal: ProposalRules,
    /// Bounds for each lever.
    pub levers: Levers,
}

/// Election timings. `calendar` must contain a `default` entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ElectionRules {
    /// Days of notice before candidacy.
    pub notice_days: u32,
    /// Days candidates may register.
    pub candidacy_days: u32,
    /// Days of voting.
    pub voting_days: u32,
    /// Days of residency required to vote.
    pub residency_days_to_vote: u32,
    /// Country code, or `default`, to the election date.
    pub calendar: BTreeMap<String, MonthDay>,
}

/// Proposal timings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposalRules {
    /// Days a proposal stays open.
    pub duration_days: u32,
    /// Yes votes divided by council size must exceed this.
    pub pass_ratio: f64,
}

/// The five levers. Shapes differ, so each is its own struct.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Levers {
    /// Property tax bounds, as a fraction per year.
    pub property_tax_rate: MinMax,
    /// Sales tax bounds, as a fraction of revenue.
    pub sales_tax_rate: MinMax,
    /// Missed votes before a councillor is removed.
    pub inactivity_n: InactivityLever,
    /// Budget items. Shares must sum to `sum`.
    pub budget: BudgetLever,
    /// Where the allowed category list comes from.
    pub zoning: ZoningLever,
}

/// Inclusive numeric bounds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MinMax {
    /// Lower bound.
    pub min: f64,
    /// Upper bound.
    pub max: f64,
}

/// Inactivity lever, including the value used before a council exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InactivityLever {
    /// Minimum missed votes.
    pub min: u32,
    /// Maximum missed votes.
    pub max: u32,
    /// Value used by an NPC council.
    pub default: u32,
}

/// Budget lever. `items` are the allowed keys and `sum` is their required total.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetLever {
    /// Item ids, for example `parks`.
    pub items: Vec<String>,
    /// Required sum of the shares.
    pub sum: f64,
}

/// Zoning lever. `categories_from` points at another bundle path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoningLever {
    /// Path of the category list. The bundle expects `businesses.categories`.
    pub categories_from: String,
}
