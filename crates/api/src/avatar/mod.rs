//! Avatar and bond services.

mod logic;

pub(crate) use logic::{
    choices, choose, diary, friends, get_avatar, nudge, passport, patch_avatar, places, publish,
    quit, settle, train, travel, travel_quote,
};
