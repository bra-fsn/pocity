//! JSONB shapes stored on `game.avatars` and shared by the economy.
//!
//! Field names match the database contract. Empty objects (`{}`), which the
//! schema uses as a default for `activity`, decode as "no value" through
//! [`Activity::from_stored`], [`Training::from_stored`], and
//! [`TravelState::from_stored`].

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{ActivityKind, CityId, PoiId, Trait, TravelMode};

/// Food, rest, and fun, each an `f32` in 0..=100.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Needs {
    /// Hunger satisfaction.
    pub food: f32,
    /// Sleep satisfaction.
    pub rest: f32,
    /// Fun satisfaction.
    pub fun: f32,
}

/// Weights from [`Trait`] to `f32` in 0..=1.
///
/// Absent traits weigh 0. Unknown trait names fail to deserialize.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct Traits(pub BTreeMap<Trait, f32>);

impl Traits {
    /// Weight of `kind`, or 0 when the avatar has no such trait.
    #[must_use]
    pub fn get(&self, kind: Trait) -> f32 {
        self.0.get(&kind).copied().unwrap_or(0.0)
    }
}

/// School the avatar is attending.
///
/// `fee_paid` is the flag stored beside the contract fields in
/// `game.avatars.training`. It defaults to false when an older payload
/// omits it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Training {
    /// Profession being trained.
    pub profession: String,
    /// School POI. Plot-shaped ids (`w…`) are valid POI ids.
    pub school_poi: PoiId,
    /// Game time when training finishes.
    pub until: DateTime<Utc>,
    /// Whether the training fee has already been posted.
    #[serde(default)]
    pub fee_paid: bool,
}

impl Training {
    /// Decodes a `training` JSONB value. SQL `null` and `{}` are `None`.
    ///
    /// # Errors
    ///
    /// Returns the serde error when the object is present but malformed.
    pub fn from_stored(value: &Value) -> Result<Option<Self>, serde_json::Error> {
        stored_option(value)
    }
}

/// An in-progress inter-city trip.
///
/// `from` and `to` are `[lon, lat]` arrays, matching `game.avatars.travel`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TravelState {
    /// Departure point.
    pub from: LonLat,
    /// Arrival point.
    pub to: LonLat,
    /// City the avatar is travelling to.
    pub to_city: CityId,
    /// Mode chosen at quote time.
    pub mode: TravelMode,
    /// Departure time.
    pub depart: DateTime<Utc>,
    /// Arrival time.
    pub arrive: DateTime<Utc>,
    /// Idempotency key of the request that booked this trip. A retry of the
    /// same request finds it here, which also covers free trips that post
    /// nothing to the ledger.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idem: Option<uuid::Uuid>,
}

impl TravelState {
    /// Decodes a `travel` JSONB value. SQL `null` and `{}` are `None`.
    ///
    /// # Errors
    ///
    /// Returns the serde error when the object is present but malformed.
    pub fn from_stored(value: &Value) -> Result<Option<Self>, serde_json::Error> {
        stored_option(value)
    }
}

/// Longitude then latitude, in degrees, serialized as a two-element array.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LonLat(
    /// Longitude in degrees.
    pub f64,
    /// Latitude in degrees.
    pub f64,
);

impl LonLat {
    /// Longitude.
    #[must_use]
    pub const fn lon(self) -> f64 {
        self.0
    }

    /// Latitude.
    #[must_use]
    pub const fn lat(self) -> f64 {
        self.1
    }
}

/// The avatar's current routine step.
///
/// `place_id` is absent when the step is not at a registry POI (sleep at
/// home still usually carries the home plot id; both plot and POI ids share
/// the `^[nwr]\d+$` form).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activity {
    /// What the avatar is doing.
    pub kind: ActivityKind,
    /// Registry place, when the step has one.
    #[serde(default)]
    pub place_id: Option<PoiId>,
    /// Place longitude.
    pub lon: f64,
    /// Place latitude.
    pub lat: f64,
    /// When this step ends.
    pub until: DateTime<Utc>,
}

impl Activity {
    /// Decodes an `activity` JSONB value. SQL `null` and `{}` are `None`.
    ///
    /// # Errors
    ///
    /// Returns the serde error when the object is present but malformed.
    pub fn from_stored(value: &Value) -> Result<Option<Self>, serde_json::Error> {
        stored_option(value)
    }
}

fn stored_option<T: for<'de> Deserialize<'de>>(
    value: &Value,
) -> Result<Option<T>, serde_json::Error> {
    if value.is_null() {
        return Ok(None);
    }
    if value.as_object().is_some_and(serde_json::Map::is_empty) {
        return Ok(None);
    }
    serde_json::from_value(value.clone()).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Trait;

    #[test]
    fn needs_and_traits_roundtrip() {
        let needs = Needs {
            food: 72.5,
            rest: 60.0,
            fun: 41.0,
        };
        let json = serde_json::to_string(&needs).expect("needs");
        assert!(json.contains("\"food\":72.5"));
        let back: Needs = serde_json::from_str(&json).expect("parse needs");
        assert_eq!(back, needs);

        let mut weights = BTreeMap::new();
        weights.insert(Trait::Foodie, 0.4);
        let traits = Traits(weights);
        let text = serde_json::to_string(&traits).expect("traits");
        let back: Traits = serde_json::from_str(&text).expect("parse traits");
        assert_eq!(back.get(Trait::Foodie), 0.4);
        assert_eq!(back.get(Trait::Sporty), 0.0);
        assert!(serde_json::from_str::<Traits>(r#"{"nope": 1.0}"#).is_err());
    }

    #[test]
    fn empty_activity_is_absent() {
        assert!(
            Activity::from_stored(&serde_json::json!({}))
                .expect("empty")
                .is_none()
        );
        let value = serde_json::json!({
            "kind": "work",
            "place_id": "n77",
            "lon": 19.05,
            "lat": 47.5,
            "until": "2026-05-01T17:00:00Z"
        });
        let activity = Activity::from_stored(&value)
            .expect("activity")
            .expect("some");
        assert_eq!(activity.kind, ActivityKind::Work);
        assert_eq!(activity.place_id.expect("place").as_str(), "n77");
    }

    #[test]
    fn travel_uses_coordinate_arrays() {
        let value = serde_json::json!({
            "from": [19.0, 47.5],
            "to": [16.3, 48.2],
            "to_city": 123,
            "mode": "train",
            "depart": "2026-05-01T08:00:00Z",
            "arrive": "2026-05-01T10:00:00Z"
        });
        let trip = TravelState::from_stored(&value)
            .expect("travel")
            .expect("some");
        assert_eq!(trip.from.lon(), 19.0);
        assert_eq!(trip.to_city.get(), 123);
        assert_eq!(trip.mode, TravelMode::Train);
    }
}
