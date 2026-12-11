//! Process state shared by the admin HTTP handlers.

use std::sync::Arc;

use object_store::ObjectStore;
use sqlx::PgPool;
use terra_core::clock::GameClock;

use crate::auth::{AdminUser, Allowlist};

/// Where the overview probes the other binaries.
#[derive(Debug, Clone)]
pub struct HealthUrls {
    /// `terra-api` `/health`.
    pub api: String,
    /// `terra-rt` `/health`.
    pub rt: String,
    /// Tick metrics, because the tick process has no public HTTP port.
    pub tick: String,
    /// Snapshot metrics, because the snapshot process has no public HTTP port.
    pub snapshot: String,
}

/// Shared handles. Cheap to clone.
#[derive(Clone)]
pub struct AppState {
    /// `terra_app` pool.
    pub pool: PgPool,
    /// Absent when NATS could not be reached at startup.
    pub nats: Option<async_nats::Client>,
    /// `S3_BUCKET_PRIVATE`.
    pub private_store: Option<Arc<dyn ObjectStore>>,
    /// `S3_BUCKET_WORLD`.
    pub world_store: Option<Arc<dyn ObjectStore>>,
    /// Passwords, lockout, and the verification cache.
    pub auth: Arc<AuthGate>,
    /// Game clock from `TICK_ACCELERATION` and `TICK_EPOCH`.
    pub clock: GameClock,
    /// Outbound HTTP for health and the alert webhook.
    pub http: reqwest::Client,
    /// `ALERT_WEBHOOK_URL`, when set.
    pub alert_webhook: Option<String>,
    /// `ALERT_INTERNAL_TOKEN`. `/internal/alerts` is closed while unset.
    pub alert_token: Option<String>,
    /// Service probe URLs.
    pub health: HealthUrls,
}

/// Verified operators plus the lockout tables.
pub struct AuthGate {
    /// Parsed `ADMIN_USERS`.
    pub users: Vec<AdminUser>,
    /// PHC used when the name is unknown, so the argon2 cost stays constant.
    pub dummy_phc: String,
    /// `ADMIN_TRUSTED_PROXIES`.
    pub trusted_proxies: crate::auth::TrustedProxies,
    /// `ADMIN_IP_ALLOWLIST`.
    pub allow: Allowlist,
    /// Failure counters.
    pub lockouts: std::sync::Mutex<crate::auth::Lockouts>,
    /// Successful header checks.
    pub cache: std::sync::Mutex<Vec<crate::auth::CacheEntry>>,
}
