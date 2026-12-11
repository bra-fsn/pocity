//! Bankruptcy state machine.
//!
//! The function is pure. The caller stores `arrears_since` and
//! `bankrupt_since` and asks again on a later tick. Grace, the fire-sale
//! price, and demolition all use the timings in `economy.bankruptcy`.

use chrono::{DateTime, TimeDelta, Utc};

use crate::config::EconomyConfig;
use crate::domain::Coins;

use super::util;

/// What the caller knows about one holding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropertyFinance {
    /// `true` once the plot has entered the fire sale.
    pub bankrupt: bool,
    /// Unpaid property tax, in centi-coins.
    pub arrears: Coins,
    /// When the current arrears run started.
    pub arrears_since: Option<DateTime<Utc>>,
    /// When the plot was marked bankrupt.
    pub bankrupt_since: Option<DateTime<Utc>>,
    /// Market value the fire-sale price is a fraction of.
    pub value: Coins,
}

/// What should happen to the holding at `now`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    /// No change.
    None,
    /// Arrears are inside the grace window.
    Warn {
        /// First instant the grace window has ended.
        grace_until: DateTime<Utc>,
    },
    /// Grace has ended. The plot goes up for sale at this price.
    GoBankrupt {
        /// `value * fire_sale_ratio`.
        fire_sale_price: Coins,
    },
    /// The fire sale has run out. The city buys it at this price and resets it.
    Demolish {
        /// Same fraction of value as the fire sale.
        price: Coins,
    },
}

/// Next transition for `state` at `now`.
///
/// A bankrupt plot waits `reset_after_days` from `bankrupt_since`, then
/// [`Transition::Demolish`]. A plot with arrears warns until
/// `arrears_since + grace_days`, then [`Transition::GoBankrupt`]. Missing
/// timestamps are treated as starting at `now`, so a fresh arrears row warns
/// instead of skipping the grace window.
#[must_use]
pub fn next_state(state: PropertyFinance, now: DateTime<Utc>, cfg: &EconomyConfig) -> Transition {
    let rules = &cfg.bankruptcy;
    let price = fire_sale_price(state.value, rules.fire_sale_ratio);
    if state.bankrupt {
        let Some(since) = state.bankrupt_since else {
            return Transition::None;
        };
        let Some(deadline) = add_days(since, rules.reset_after_days) else {
            return Transition::None;
        };
        if now >= deadline {
            return Transition::Demolish { price };
        }
        return Transition::None;
    }
    if state.arrears.centi() <= 0 {
        return Transition::None;
    }
    let since = state.arrears_since.unwrap_or(now);
    let Some(grace_until) = add_days(since, rules.grace_days) else {
        return Transition::None;
    };
    if now >= grace_until {
        Transition::GoBankrupt {
            fire_sale_price: price,
        }
    } else {
        Transition::Warn { grace_until }
    }
}

fn fire_sale_price(value: Coins, ratio: f64) -> Coins {
    if value.centi() <= 0 || !ratio.is_finite() || ratio <= 0.0 {
        return Coins::ZERO;
    }
    util::scale_price(value, ratio).unwrap_or(Coins::ZERO)
}

fn add_days(ts: DateTime<Utc>, days: u32) -> Option<DateTime<Utc>> {
    let delta = TimeDelta::try_days(i64::from(days))?;
    ts.checked_add_signed(delta)
}
