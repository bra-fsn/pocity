//! Hourly city tick.
//!
//! A scheduler enqueues one job per active city per game hour. Workers run
//! that job as an ordered pipeline of stages inside one database transaction.
//! Ledger posts use a deterministic idempotency key, so a retried city-hour
//! cannot double-pay.
//!
//! Row types and SQL live in [`store`]; the economy rules come from
//! `terra-core::economy`, with [`rules`] holding only the adapters between the
//! two.

#![forbid(unsafe_code)]
// Deliberate, crate-wide: stage bodies are long straight-line SQL/ledger code,
// the row structs mirror table flags, and the public helpers take std HashSets.
#![allow(
    clippy::too_many_lines,
    clippy::struct_excessive_bools,
    clippy::implicit_hasher
)]

pub mod ctx;
pub mod idem;
pub mod job;
pub mod ledger;
pub mod pipeline;
pub mod race;
pub mod reality;
pub mod rules;
pub mod schedule;
pub mod scheduler;
pub mod stages;
pub mod store;
pub mod weather;
pub mod worker;

/// Test helpers. T16 fills this module.
#[cfg(test)]
pub(crate) mod testutil;

/// Domain codecs for `sqlx` are implemented in `terra-db`.
#[allow(unused_imports)]
use terra_db as _;

pub use ctx::{
    AvatarRow, BusinessRow, CityCtx, CityEvent, CityFacts, CityMetrics, Competitor, HourOutcome,
    JobError, LocalTime, MetricsWeather, Notice, Place, Stage, Tx, WeatherSample,
};
pub use idem::{TICK_NS, ledger_idem};
pub use job::{JobEnv, probe_city_hour, run_city_hour};
pub use ledger::LedgerBatch;
pub use schedule::{catch_up, hour_to_process};
