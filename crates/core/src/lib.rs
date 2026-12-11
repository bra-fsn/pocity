//! Shared domain types, the config bundle, and the CEL formula engine.
//!
//! # Coin scale
//!
//! One coin is one PPP international dollar (the reality snapshot's base
//! year). Internally [`domain::Coins`] stores **centi-coins**: an `i64`
//! where 1 coin = 100. Config YAML writes amounts in coins, decimals
//! allowed; convert at the boundary with [`domain::Coins::from_coins_f64`].
//! Ledger balances and API amounts stay in centi-coins. Arithmetic is
//! checked: overflow is an error, never a wrap.
//!
//! # CEL
//!
//! Designer formulas (`*_expr` keys, and `*_when_expr`) are
//! [Common Expression Language](https://cel.dev) programs compiled by
//! [`cel::Formula`].
//!
//! - Evaluation does no I/O and cannot reach the filesystem, network, or clock.
//! - An expression may only name the variables documented for that key.
//!   Those sets live next to the compiler as `*_VARS` constants.
//! - Custom functions are `min`, `max`, `clamp`, `exp`, `ln`, `pow`,
//!   `sqrt`, `abs`, and `floor`.
//! - A numeric result that is not finite is an error.
//! - Expressions longer than 2,000 characters are rejected.
//! - Inside a formula, money is in coins (not centi-coins). Convert with
//!   [`domain::Coins`] when the value crosses back into the ledger.
//!
//! [`cel::CompiledBundle`] holds one validated [`config::Bundle`] plus every
//! formula compiled once, and is what services share behind
//! [`config_watch::ConfigHandle`].

#![forbid(unsafe_code)]

pub mod cel;
pub mod clock;
pub mod config;
pub mod config_watch;
pub mod domain;
pub mod economy;
pub mod ids;
pub mod net;
pub mod reality;
