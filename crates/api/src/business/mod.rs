//! Business services.

pub(crate) mod econ;
pub(crate) mod fail;
pub(crate) mod host;
pub(crate) mod logic;
pub(crate) mod model;
pub(crate) mod rules;
pub(crate) mod store;

#[cfg(test)]
mod flow;
#[cfg(not(test))]
mod live;
#[cfg(test)]
mod world;

pub(crate) use logic::{
    close_business, fire, get_business, hire, open_business, patch_business, release,
};
