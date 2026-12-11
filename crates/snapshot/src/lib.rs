//! Public city and map snapshots.
//!
//! After each tick, [`service::Service`] writes the aggregated view of every
//! changed city to object storage. Spectators and map layers read those files
//! through the CDN and never touch the database.
//!
//! Tile indexes match `web/js/coords.js` at zoom 14. JSON shapes match the
//! storage contract. NPC vacancy counts call `terra_core::economy::npc`.
//! The tile queries stand in for `terra-db::snapshot` until that module exists.

#![forbid(unsafe_code)]
// The in-memory object store and the test fakes implement async traits without awaiting.
#![allow(clippy::unused_async_trait_impl)]

pub mod events;
pub mod model;
pub mod npc;
pub mod objects;
pub mod publish;
pub mod queries;
pub mod service;
pub mod source;
pub mod tiles;

pub use publish::{DirtySet, FlushReport, Publisher};
pub use service::Service;
pub use tiles::Tile;
