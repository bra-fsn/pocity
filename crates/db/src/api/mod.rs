//! Queries the HTTP api runs that no other module covers.
//!
//! Moved here from the api crate so that all SQL lives in `terra-db`. Money
//! and plot lifecycle go through [`crate::ledger`] and [`crate::lifecycle`],
//! not through this module.

pub mod business;
pub mod civic;
pub mod game;
pub mod health;
pub mod ledger;
pub mod market;
