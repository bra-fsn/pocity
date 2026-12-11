//! `features.yaml`.
//!
//! [`PublicFeatures`] is the same file without [`FeaturesConfig::rate_limits`],
//! which is what [`crate::config::Bundle::public_view`] serves.

use serde::{Deserialize, Serialize};

/// Feature flags, rate limits, simulation bounds, and auth limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeaturesConfig {
    /// Informational file version.
    pub version: u32,
    /// Switches for subsystems.
    pub flags: FeatureFlags,
    /// Token buckets for the API. Omitted from the public config.
    pub rate_limits: RateLimits,
    /// `configctl simulate` fails when a day moves past these.
    pub sim_bounds: SimBounds,
    /// Magic-link quotas.
    pub auth: AuthLimits,
    /// Where `GET /geo` points when an address has no location. Budapest if absent.
    #[serde(default)]
    pub featured_city: FeaturedCity,
}

/// The fallback city for `GET /geo`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeaturedCity {
    /// Display name.
    pub name: String,
    /// ISO 3166-1 alpha-2 country code.
    pub country: String,
    /// Longitude, degrees.
    pub lon: f64,
    /// Latitude, degrees.
    pub lat: f64,
}

impl Default for FeaturedCity {
    fn default() -> Self {
        Self {
            name: String::from("Budapest"),
            country: String::from("HU"),
            lon: 19.04,
            lat: 47.50,
        }
    }
}

/// The public subset of [`FeaturesConfig`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PublicFeatures {
    /// Informational file version.
    pub version: u32,
    /// Switches for subsystems.
    pub flags: FeatureFlags,
    /// Simulation bounds.
    pub sim_bounds: SimBounds,
    /// Magic-link quotas.
    pub auth: AuthLimits,
}

impl FeaturesConfig {
    /// Drops rate limits.
    #[must_use]
    pub fn public_view(&self) -> PublicFeatures {
        PublicFeatures {
            version: self.version,
            flags: self.flags.clone(),
            sim_bounds: self.sim_bounds.clone(),
            auth: self.auth,
        }
    }
}

/// Feature switches. Each flag is independent, matching `features.yaml`.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureFlags {
    /// Bank deposits and mortgages.
    pub banks: bool,
    /// Councils and elections.
    pub civic: bool,
    /// Hazard damage.
    pub hazards: bool,
    /// Weather changing business demand.
    pub weather_demand: bool,
    /// Friendships.
    pub friendships: bool,
    /// Lets an admin trigger a test hazard. Off unless the file says otherwise.
    #[serde(default)]
    pub admin_test_hazards: bool,
}

/// Per-account token buckets. Mutations use `mutate_per_s` sustained and
/// `mutate_burst` burst. Reads use `read_per_s`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RateLimits {
    /// Sustained mutations per second.
    pub mutate_per_s: u32,
    /// Mutation burst.
    pub mutate_burst: u32,
    /// Reads per second.
    pub read_per_s: u32,
}

/// Limits checked by the economy simulation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimBounds {
    /// Maximum absolute fractional change in coin supply from one day to the next.
    pub max_supply_drift_per_day: f64,
    /// Maximum drop in an NPC share from one day to the next.
    pub max_npc_share_drop_per_day: f64,
}

/// Magic-link quotas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthLimits {
    /// Links a single address may request per hour.
    pub magic_links_per_hour: u32,
    /// Minutes until a link expires.
    pub token_minutes: u32,
}
