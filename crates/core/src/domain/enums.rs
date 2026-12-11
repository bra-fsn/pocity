//! Closed sets from the domain contract.
//!
//! Each enum's `Display` / `FromStr` spelling is the SQL `text` value and
//! the JSON string. [`Self::ALL`] lists the variants this crate knows.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// An enum wire value this crate does not know.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown {kind} {value}")]
pub struct UnknownEnum {
    /// Enum name, for logs.
    pub kind: &'static str,
    /// The rejected wire string.
    pub value: String,
}

macro_rules! domain_enum {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $($variant:ident = $wire:literal),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        $vis enum $name {
            $(
                #[doc = concat!("Wire value `", $wire, "`.")]
                $variant
            ),+
        }

        impl $name {
            /// Every variant known to this crate, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Wire spelling stored in SQL and JSON.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire),+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = UnknownEnum;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value {
                    $($wire => Ok(Self::$variant),)+
                    _ => Err(UnknownEnum {
                        kind: stringify!($name),
                        value: value.to_owned(),
                    }),
                }
            }
        }
    };
}

domain_enum! {
    /// Who holds a plot, or why it cannot be bought.
    pub enum PlotStatus {
        Npc = "npc",
        Owned = "owned",
        Bankrupt = "bankrupt",
        Landmark = "landmark",
        Public = "public",
    }
}

domain_enum! {
    /// Registry building class used by plot value.
    pub enum PlotKind {
        Residential = "residential",
        Commercial = "commercial",
        Mixed = "mixed",
        Civic = "civic",
        Industrial = "industrial",
        Other = "other",
    }
}

domain_enum! {
    /// A player-run business category.
    ///
    /// New categories are likely, so this enum is non-exhaustive.
    #[non_exhaustive]
    pub enum BusinessCategory {
        Groceries = "groceries",
        Cafe = "cafe",
        Restaurant = "restaurant",
        Bar = "bar",
        Clothing = "clothing",
        Home = "home",
        Pharmacy = "pharmacy",
        Vehicles = "vehicles",
        Electronics = "electronics",
        Leisure = "leisure",
        Hobby = "hobby",
        PersonalCare = "personal_care",
        Hotel = "hotel",
    }
}

domain_enum! {
    /// A public building kind. Workplaces may also use [`BusinessCategory`] or `office`.
    #[non_exhaustive]
    pub enum CivicKind {
        School = "school",
        University = "university",
        College = "college",
        Kindergarten = "kindergarten",
        Hospital = "hospital",
        Clinic = "clinic",
        Bank = "bank",
        Police = "police",
        FireStation = "fire_station",
        Townhall = "townhall",
        PlaceOfWorship = "place_of_worship",
        Library = "library",
        Museum = "museum",
        PostOffice = "post_office",
    }
}

domain_enum! {
    /// Menu price band. The multipliers live in config.
    pub enum PriceLevel {
        Budget = "budget",
        Standard = "standard",
        Premium = "premium",
    }
}

domain_enum! {
    /// Named opening-hours preset. The clock hours live in config.
    pub enum OpeningHours {
        Day = "day",
        Evening = "evening",
        Late = "late",
    }
}

domain_enum! {
    /// Where an avatar sleeps.
    pub enum Housing {
        Homeless = "homeless",
        Renter = "renter",
        Owner = "owner",
    }
}

domain_enum! {
    /// Wage band earned from hours worked.
    pub enum Seniority {
        Junior = "junior",
        Regular = "regular",
        Senior = "senior",
    }
}

domain_enum! {
    /// One of the three avatar needs. Each value is an `f32` in 0..=100.
    pub enum Need {
        Food = "food",
        Rest = "rest",
        Fun = "fun",
    }
}

domain_enum! {
    /// A weighted personality tag. Each weight is an `f32` in 0..=1.
    #[non_exhaustive]
    pub enum Trait {
        Foodie = "foodie",
        Sporty = "sporty",
        NightOwl = "night_owl",
        Bookworm = "bookworm",
        Explorer = "explorer",
        Social = "social",
        Homebody = "homebody",
    }
}

domain_enum! {
    /// A hobby an avatar can be assigned.
    #[non_exhaustive]
    pub enum Hobby {
        Sport = "sport",
        Reading = "reading",
        Cinema = "cinema",
        Music = "music",
        Food = "food",
        Nature = "nature",
        Shopping = "shopping",
        Nightlife = "nightlife",
        Culture = "culture",
    }
}

domain_enum! {
    /// How an avatar travels between cities.
    pub enum TravelMode {
        Walk = "walk",
        Bus = "bus",
        Train = "train",
        Flight = "flight",
    }
}

domain_enum! {
    /// Lifecycle of a rental listing.
    pub enum RentalStatus {
        Listed = "listed",
        Occupied = "occupied",
        Ended = "ended",
    }
}

domain_enum! {
    /// Why an auction exists.
    pub enum AuctionKind {
        FireSale = "fire_sale",
        CityAuction = "city_auction",
    }
}

domain_enum! {
    /// Lifecycle of an auction.
    pub enum AuctionStatus {
        Open = "open",
        Settled = "settled",
        Cancelled = "cancelled",
    }
}

domain_enum! {
    /// Whether a player business is trading.
    pub enum BusinessStatus {
        Open = "open",
        Closed = "closed",
    }
}

domain_enum! {
    /// The two daily choice slots.
    pub enum DailySlot {
        Morning = "morning",
        Evening = "evening",
    }
}

domain_enum! {
    /// How well an avatar knows a place. Visit thresholds live in config.
    pub enum Familiarity {
        New = "new",
        Known = "known",
        Regular = "regular",
        Favourite = "favourite",
    }
}

domain_enum! {
    /// A hazard family. Per-kind radius and rates live in config and reality.
    #[non_exhaustive]
    pub enum HazardKind {
        Earthquake = "earthquake",
        Flood = "flood",
        Fire = "fire",
        Storm = "storm",
        Volcano = "volcano",
        Drought = "drought",
    }
}

domain_enum! {
    /// Phase of a city election.
    pub enum ElectionPhase {
        Notice = "notice",
        Candidacy = "candidacy",
        Voting = "voting",
        Closed = "closed",
    }
}

domain_enum! {
    /// A council lever. Bounds live in `civic.yaml`.
    pub enum Lever {
        PropertyTaxRate = "property_tax_rate",
        SalesTaxRate = "sales_tax_rate",
        Zoning = "zoning",
        InactivityN = "inactivity_n",
        Budget = "budget",
    }
}

domain_enum! {
    /// Deterministic NPC owner class for a plot with no holdings row.
    pub enum NpcOwner {
        Resident = "resident",
        Company = "company",
        Municipality = "municipality",
    }
}

domain_enum! {
    /// What an avatar is doing right now.
    #[non_exhaustive]
    pub enum ActivityKind {
        Breakfast = "breakfast",
        Work = "work",
        Lunch = "lunch",
        Hobby = "hobby",
        Dinner = "dinner",
        Shopping = "shopping",
        Sleep = "sleep",
        Nudge = "nudge",
        School = "school",
        Travel = "travel",
    }
}

domain_enum! {
    /// Derived mood. The first matching `needs.mood_rules` entry wins.
    pub enum Mood {
        Happy = "happy",
        Content = "content",
        Hungry = "hungry",
        Tired = "tired",
        Bored = "bored",
        Grumpy = "grumpy",
    }
}

/// A workplace named in `professions.yaml` is a business category, a civic
/// kind, or the special `office` kind.
///
/// # Errors
///
/// Returns the rejected name when it is none of those.
pub fn parse_workplace(value: &str) -> Result<Workplace, UnknownEnum> {
    if value == "office" {
        return Ok(Workplace::Office);
    }
    if let Ok(category) = BusinessCategory::from_str(value) {
        return Ok(Workplace::Business(category));
    }
    if let Ok(civic) = CivicKind::from_str(value) {
        return Ok(Workplace::Civic(civic));
    }
    Err(UnknownEnum {
        kind: "workplace",
        value: value.to_owned(),
    })
}

/// A profession workplace after parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Workplace {
    /// A [`BusinessCategory`].
    Business(BusinessCategory),
    /// A [`CivicKind`].
    Civic(CivicKind),
    /// A commercial or mixed building with no business.
    Office,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip<T>(value: T)
    where
        T: Copy + PartialEq + fmt::Debug + fmt::Display + FromStr<Err = UnknownEnum>,
    {
        let wire = value.to_string();
        let parsed = T::from_str(&wire).expect("wire form parses");
        assert_eq!(parsed, value);
    }

    #[test]
    fn every_variant_roundtrips() {
        for value in PlotStatus::ALL {
            roundtrip(*value);
        }
        for value in BusinessCategory::ALL {
            roundtrip(*value);
        }
        for value in CivicKind::ALL {
            roundtrip(*value);
        }
        for value in ActivityKind::ALL {
            roundtrip(*value);
        }
        for value in Mood::ALL {
            roundtrip(*value);
        }
        for value in HazardKind::ALL {
            roundtrip(*value);
        }
    }

    #[test]
    fn office_is_a_workplace_and_unknowns_are_not() {
        assert_eq!(
            parse_workplace("office").expect("office"),
            Workplace::Office
        );
        assert!(matches!(
            parse_workplace("cafe").expect("cafe"),
            Workplace::Business(BusinessCategory::Cafe)
        ));
        assert!(matches!(
            parse_workplace("library").expect("library"),
            Workplace::Civic(CivicKind::Library)
        ));
        assert!(parse_workplace("spaceship").is_err());
    }
}
