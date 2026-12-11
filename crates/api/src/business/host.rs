//! Clock and config this module reads from [`AppState`](crate::state::AppState).

use std::sync::Arc;

use chrono::{DateTime, Utc};
use terra_core::cel::CompiledBundle;

use crate::state::AppState;

/// The bundle currently in force.
pub(crate) fn bundle(state: &AppState) -> Arc<CompiledBundle> {
    state.config.current()
}

/// Game time. Never wall-clock `Utc::now` directly.
pub(crate) fn now(state: &AppState) -> DateTime<Utc> {
    state.clock.now()
}
