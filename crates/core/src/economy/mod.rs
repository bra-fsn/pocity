//! Pure economy rules and the offline city simulation.
//!
//! Rule functions do not read the clock, the filesystem, or process-global
//! state. [`sim::run`] is the exception: it loads `config/sim/<city>.yaml`
//! because `configctl simulate` only passes the city name and the day count.

pub mod bank;
pub mod bankruptcy;
pub mod bond;
pub mod business;
pub mod civic;
pub mod demand;
pub mod error;
pub mod hazard;
pub mod indices;
pub mod inputs;
pub mod needs;
pub mod npc;
pub mod routine;
pub mod sim;
pub mod tax;
pub mod travel;
pub mod value;
pub mod wages;
pub mod weather;

mod util;

pub use error::EconomyError;
