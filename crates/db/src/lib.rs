//! Repository layer over the `game` and `registry` schemas.
//!
//! All SQL for the game lives here. Callers open a [`Tx`] with [`Db::tx`] and
//! pass it to the repository functions, so a tick or a request can commit or
//! roll back as one unit. Money moves only through [`ledger`], which calls
//! `game.post_tx`.
//!
//! Repository functions take several arguments because they mirror the columns
//! they write.

#![forbid(unsafe_code)]
#![allow(clippy::too_many_arguments)]

pub mod accounts;
pub mod admin;
#[allow(missing_docs, clippy::must_use_candidate, clippy::missing_panics_doc)]
pub mod api;
pub mod avatars;
pub mod bank;
pub mod bond;
pub mod businesses;
pub mod cities;
pub mod civic;
pub mod error;
pub mod holdings;
pub mod idempotency;
pub mod ledger;
pub mod lifecycle;
pub mod market;
pub mod notifications;
pub mod ops;
pub mod reality;
pub mod registry;
pub mod rentals;
pub mod snapshot;
pub mod testing;
pub mod tick_civic;
pub mod tick_world;
pub mod ticks;

mod conn;
mod encode;
mod geo;

pub use conn::{Db, Supply, Tx, watch_ledger_commits, with_retry};
pub use encode::unknown_categories_seen;
pub use error::DbError;
pub use geo::BBox;
