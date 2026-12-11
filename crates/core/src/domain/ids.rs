//! Identifier newtypes.
//!
//! `PlotId` and `PoiId` accept only `n`, `w`, or `r` followed by digits
//! (`w24435121`). `UUID` identifiers are stored as `UUIDv7` at creation; this
//! module accepts any UUID on parse so older rows still load.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// A string is not an identifier of the expected kind.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum IdParseError {
    /// Plot id was not `^[nwr]\d+$`.
    #[error("invalid plot id {0}")]
    Plot(String),
    /// POI id was not `^[nwr]\d+$`.
    #[error("invalid poi id {0}")]
    Poi(String),
    /// Account and other UUID ids must be canonical UUIDs.
    #[error("invalid uuid")]
    Uuid,
    /// City id was not an integer.
    #[error("invalid city id")]
    City,
}

fn is_osm_id(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some('n' | 'w' | 'r') => {}
        _ => return false,
    }
    let mut digits = 0usize;
    for ch in chars {
        if !ch.is_ascii_digit() {
            return false;
        }
        digits += 1;
    }
    digits > 0
}

macro_rules! uuid_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            /// Wraps an existing UUID.
            #[must_use]
            pub const fn from_uuid(id: Uuid) -> Self {
                Self(id)
            }

            /// The inner UUID.
            #[must_use]
            pub const fn as_uuid(self) -> Uuid {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }

        impl From<Uuid> for $name {
            fn from(id: Uuid) -> Self {
                Self(id)
            }
        }

        impl FromStr for $name {
            type Err = IdParseError;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Uuid::parse_str(value).map(Self).map_err(|_| IdParseError::Uuid)
            }
        }

        impl TryFrom<String> for $name {
            type Error = IdParseError;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                value.parse()
            }
        }

        impl AsRef<Uuid> for $name {
            fn as_ref(&self) -> &Uuid {
                &self.0
            }
        }
    };
}

uuid_id! {
    /// Player account. An avatar is 1:1 with its account, so it uses the same id.
    AccountId
}
uuid_id! {
    /// A player-run business.
    BusinessId
}
uuid_id! {
    /// An auction.
    AuctionId
}
uuid_id! {
    /// A rental unit listing.
    RentalId
}
uuid_id! {
    /// A mortgage.
    MortgageId
}
uuid_id! {
    /// A council proposal.
    ProposalId
}
uuid_id! {
    /// A city election.
    ElectionId
}
uuid_id! {
    /// A ledger transaction.
    TxId
}

/// OSM building id: `w<way>` or `r<relation>`, and `n<node>` when a node is used.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlotId(String);

impl PlotId {
    /// Parses a plot id.
    ///
    /// # Errors
    ///
    /// [`IdParseError::Plot`] when the value is not `^[nwr]\d+$`.
    pub fn new(value: impl Into<String>) -> Result<Self, IdParseError> {
        let value = value.into();
        if is_osm_id(&value) {
            Ok(Self(value))
        } else {
            Err(IdParseError::Plot(value))
        }
    }

    /// Borrowed id text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PlotId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for PlotId {
    type Err = IdParseError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl TryFrom<String> for PlotId {
    type Error = IdParseError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl AsRef<str> for PlotId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

/// OSM point of interest id: `n<node>`, `w<way>`, or `r<relation>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PoiId(String);

impl PoiId {
    /// Parses a POI id.
    ///
    /// # Errors
    ///
    /// [`IdParseError::Poi`] when the value is not `^[nwr]\d+$`.
    pub fn new(value: impl Into<String>) -> Result<Self, IdParseError> {
        let value = value.into();
        if is_osm_id(&value) {
            Ok(Self(value))
        } else {
            Err(IdParseError::Poi(value))
        }
    }

    /// Borrowed id text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PoiId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for PoiId {
    type Err = IdParseError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl TryFrom<String> for PoiId {
    type Error = IdParseError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl AsRef<str> for PoiId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

/// OSM relation id of a municipality, or of the city where districts are separate relations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CityId(pub i64);

impl CityId {
    /// Wraps a relation id.
    #[must_use]
    pub const fn new(id: i64) -> Self {
        Self(id)
    }

    /// The numeric relation id.
    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

impl fmt::Display for CityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<i64> for CityId {
    fn from(id: i64) -> Self {
        Self(id)
    }
}

impl FromStr for CityId {
    type Err = IdParseError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value
            .parse::<i64>()
            .map(Self)
            .map_err(|_| IdParseError::City)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plot_and_poi_ids_reject_bad_shapes() {
        assert_eq!(PlotId::new("w24435121").expect("way").as_str(), "w24435121");
        assert!(PoiId::new("n12").is_ok());
        assert!(PlotId::new("r9").is_ok());
        assert!(PlotId::new("W1").is_err());
        assert!(PlotId::new("w").is_err());
        assert!(PlotId::new("x1").is_err());
        assert!(PoiId::new("").is_err());
        let parsed = "w24435121".parse::<PlotId>().expect("from str");
        assert_eq!(parsed.to_string(), "w24435121");
        let owned = PlotId::try_from("n3".to_owned()).expect("try from");
        assert_eq!(owned.as_str(), "n3");
    }

    #[test]
    fn uuid_and_city_roundtrip() {
        let id = Uuid::nil();
        let account = AccountId::from_uuid(id);
        assert_eq!(
            account.to_string().parse::<AccountId>().expect("uuid"),
            account
        );
        assert!("not-a-uuid".parse::<BusinessId>().is_err());
        let city = "1244004".parse::<CityId>().expect("city");
        assert_eq!(city.get(), 1_244_004);
        assert_eq!(city.to_string(), "1244004");
    }
}
