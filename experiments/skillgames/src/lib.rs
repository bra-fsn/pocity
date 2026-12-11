//! Terrastead skill-games experiment: server-authoritative skill games with a coin
//! sink, tournaments and duels. See the README for the design and its limits.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod engine;
pub mod error;
pub mod fairness;
pub mod games;
pub mod ledger;
pub mod money;
pub mod payout;
pub mod rng;
pub mod web;
