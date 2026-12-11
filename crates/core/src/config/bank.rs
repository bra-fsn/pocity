//! `bank.yaml`.

use serde::{Deserialize, Serialize};

/// Mortgages and deposits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BankConfig {
    /// Informational file version.
    pub version: u32,
    /// Loan terms.
    pub mortgage: MortgageRules,
    /// Deposit interest.
    pub deposit: DepositRules,
}

/// Mortgage offer parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MortgageRules {
    /// Maximum principal as a fraction of plot value.
    pub ltv: f64,
    /// Annual rate as a fraction.
    ///
    /// Variables: [`MORTGAGE_APR_VARS`](crate::cel::MORTGAGE_APR_VARS).
    pub apr_expr: String,
    /// Term length in days.
    pub term_days: u32,
    /// Missed days before the loan defaults.
    pub default_after_missed_days: u32,
}

/// Deposit interest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DepositRules {
    /// Annual rate as a fraction.
    ///
    /// Variables: [`DEPOSIT_APR_VARS`](crate::cel::DEPOSIT_APR_VARS).
    pub apr_expr: String,
}
