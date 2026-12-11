//! Latest reality snapshot per country.
//!
//! The cache drops when `world.reality.updated` arrives. A country with no
//! row uses [`RealitySnapshot::sample`] and logs a warning.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use terra_core::reality::RealitySnapshot;
use tokio::sync::Mutex;

use crate::store::Db;

/// Process-local snapshots.
pub struct RealityCache {
    rows: Mutex<HashMap<String, Arc<RealitySnapshot>>>,
}

impl RealityCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self {
            rows: Mutex::new(HashMap::new()),
        }
    }

    /// Drops every cached country.
    pub async fn invalidate(&self) {
        self.rows.lock().await.clear();
    }

    /// The latest snapshot for `country`, or the built-in sample.
    pub async fn get(&self, db: &Db, country: &str) -> Arc<RealitySnapshot> {
        let key = country.trim().to_owned();
        if let Some(hit) = self.rows.lock().await.get(&key).cloned() {
            return hit;
        }
        let snap = load(db, &key).await;
        self.rows.lock().await.insert(key, Arc::clone(&snap));
        snap
    }
}

impl Default for RealityCache {
    fn default() -> Self {
        Self::new()
    }
}

async fn load(db: &Db, country: &str) -> Arc<RealitySnapshot> {
    match crate::store::latest_reality(db, country).await {
        Ok(Some(value)) => match serde_json::from_value::<RealitySnapshot>(value) {
            Ok(snap) => Arc::new(snap),
            Err(err) => {
                tracing::warn!(country, error = %err, "reality snapshot did not decode; using the sample");
                Arc::new(RealitySnapshot::sample())
            }
        },
        Ok(None) => {
            tracing::warn!(country, "reality snapshot is missing; using the sample");
            Arc::new(RealitySnapshot::sample())
        }
        Err(err) => {
            tracing::warn!(country, error = %err, "reality snapshot lookup failed; using the sample");
            Arc::new(RealitySnapshot::sample())
        }
    }
}

/// Country code from a `world.reality.updated` payload, when it has one.
#[must_use]
pub fn country_of(payload: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(payload).ok()?;
    value
        .get("country")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}
