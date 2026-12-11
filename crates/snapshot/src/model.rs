//! JSON documents written under `snap/`.
//!
//! Field names and the tile plot keys match the storage contract. `npc_council`
//! is required by the snapshot task and is not listed in that contract yet.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// `max-age=60` from the storage contract for every `snap/` object.
pub const CACHE_CONTROL: &str = "max-age=60";

/// `snap/index.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexFile {
    /// Hour the index was published for.
    pub hour: DateTime<Utc>,
    /// Active cities, ordered by `city_id`.
    pub cities: Vec<IndexCity>,
}

/// One city in [`IndexFile`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexCity {
    /// Registry city id.
    pub city_id: i64,
    /// Local name from the registry.
    pub name: String,
    /// Member count.
    pub members: i64,
    /// Centre longitude.
    pub lon: f64,
    /// Centre latitude.
    pub lat: f64,
    /// Hour this city's snapshot was last refreshed.
    pub updated_hour: DateTime<Utc>,
}

/// `snap/city/<id>.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CityFile {
    /// Registry city id.
    pub city_id: i64,
    /// Game hour the snapshot describes.
    pub hour: DateTime<Utc>,
    /// Council levers.
    pub rules: Rules,
    /// Member count.
    pub members: i64,
    /// Council display names, oldest member first.
    pub council: Vec<String>,
    /// `true` while the council is still NPC-run.
    pub npc_council: bool,
    /// Metrics of the last recorded hour.
    pub metrics: CityMetrics,
    /// Up to 50 public events from the last 24 hours.
    pub events_24h: Vec<PublicEvent>,
}

/// Levers stored on `game.city_state`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    /// Property tax as a fraction of value per year.
    pub property_tax_rate: f64,
    /// Sales tax as a fraction of revenue.
    pub sales_tax_rate: f64,
    /// Land use or district to allowed categories.
    pub zoning: serde_json::Value,
    /// Missed votes before a councillor is removed.
    pub inactivity_n: u32,
    /// Budget item to share.
    pub budget: serde_json::Value,
}

/// One public city event, kept for `events_24h`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicEvent {
    /// Event kind.
    pub kind: String,
    /// Plot the event refers to, when it has one.
    pub plot: Option<String>,
    /// Event time.
    pub time: DateTime<Utc>,
}

/// City metrics. The shape matches the NATS `CityMetrics` object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CityMetrics {
    /// Players who count as members.
    #[serde(default)]
    pub members: i64,
    /// Avatars currently in the city.
    #[serde(default)]
    pub avatars_present: i64,
    /// Compounded price index.
    #[serde(default = "one")]
    pub price_index: f64,
    /// Compounded wage index.
    #[serde(default = "one")]
    pub wage_index: f64,
    /// Wages paid this hour, centi-coins.
    #[serde(default)]
    pub wages_paid: i64,
    /// NPC spend at player businesses, centi-coins.
    #[serde(default)]
    pub npc_spend_at_players: i64,
    /// Player spend at NPC businesses, centi-coins.
    #[serde(default)]
    pub player_spend_at_npc: i64,
    /// Player spend at player businesses, centi-coins.
    #[serde(default)]
    pub player_spend_at_players: i64,
    /// Rent paid, centi-coins.
    #[serde(default)]
    pub rent_paid: i64,
    /// Taxes collected, centi-coins.
    #[serde(default)]
    pub taxes_collected: i64,
    /// Upkeep burned, centi-coins.
    #[serde(default)]
    pub upkeep: i64,
    /// Repair spend, centi-coins.
    #[serde(default)]
    pub repairs: i64,
    /// Open player businesses.
    #[serde(default)]
    pub business_count: i64,
    /// Sum of business profit, centi-coins.
    #[serde(default)]
    pub business_profit_total: i64,
    /// Open listings.
    #[serde(default)]
    pub listings: i64,
    /// Open auctions.
    #[serde(default)]
    pub auctions_open: i64,
    /// City vacancy rate.
    #[serde(default = "default_vacancy")]
    pub vacancy_rate: f64,
    /// Plots in bankruptcy.
    #[serde(default)]
    pub bankrupt_plots: i64,
    /// Weather sample stored with the hour.
    #[serde(default)]
    pub weather: WeatherMetrics,
}

impl Default for CityMetrics {
    fn default() -> Self {
        Self {
            members: 0,
            avatars_present: 0,
            price_index: 1.0,
            wage_index: 1.0,
            wages_paid: 0,
            npc_spend_at_players: 0,
            player_spend_at_npc: 0,
            player_spend_at_players: 0,
            rent_paid: 0,
            taxes_collected: 0,
            upkeep: 0,
            repairs: 0,
            business_count: 0,
            business_profit_total: 0,
            listings: 0,
            auctions_open: 0,
            vacancy_rate: default_vacancy(),
            bankrupt_plots: 0,
            weather: WeatherMetrics::default(),
        }
    }
}

fn one() -> f64 {
    1.0
}

fn default_vacancy() -> f64 {
    0.05
}

/// Weather object nested in [`CityMetrics`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherMetrics {
    /// Cloud cover, 0..=1.
    #[serde(default)]
    pub cloud: f64,
    /// Precipitation.
    #[serde(default)]
    pub precip: f64,
    /// Weather type code.
    #[serde(default, rename = "type")]
    pub kind: i64,
    /// Temperature in celsius.
    #[serde(default)]
    pub temp_c: f64,
}

impl Default for WeatherMetrics {
    fn default() -> Self {
        Self {
            cloud: 0.0,
            precip: 0.0,
            kind: 0,
            temp_c: 0.0,
        }
    }
}

/// `snap/tiles/14/<x>/<y>.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileFile {
    /// Game hour the tile was published for.
    pub hour: DateTime<Utc>,
    /// Plots with a holding, keyed by plot id.
    pub plots: BTreeMap<String, PlotSnap>,
    /// Listed player rentals plus NPC vacant units.
    pub rentals: RentalsSnap,
}

/// One plot in a tile file. Keys are the short names from the storage contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlotSnap {
    /// `owned`, `bankrupt`, or `landmark`.
    pub s: PlotLayerStatus,
    /// Owner display name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub o: Option<String>,
    /// Owner account id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oid: Option<String>,
    /// Open player business category.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub b: Option<String>,
    /// Listed rent per day, centi-coins.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r: Option<i64>,
    /// 1 when a player unit is listed, omitted otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub v: Option<u8>,
    /// Fire-sale price, centi-coins, when bankrupt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fs: Option<i64>,
    /// Centroid `[lon, lat]`.
    pub c: [f64; 2],
    /// Simplified outer ring, `[lon, lat]` pairs.
    pub g: Vec<[f64; 2]>,
    /// Building height in metres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub h: Option<f64>,
}

/// Status stored on a snapshot plot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlotLayerStatus {
    /// A player holds the plot.
    Owned,
    /// The plot is in the fire sale.
    Bankrupt,
    /// Reserved landmark status.
    Landmark,
}

impl PlotLayerStatus {
    /// Parses the three statuses the tile file can store.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "owned" => Some(Self::Owned),
            "bankrupt" => Some(Self::Bankrupt),
            "landmark" => Some(Self::Landmark),
            _ => None,
        }
    }
}

/// Tile rental summary. Amounts are centi-coins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RentalsSnap {
    /// Listed player units plus NPC vacant units.
    pub count: u64,
    /// Lowest rent per day among those units.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    /// Highest rent per day among those units.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
}

impl RentalsSnap {
    /// No vacancies.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            count: 0,
            min: None,
            max: None,
        }
    }

    /// Adds `n` units at `rent` centi-coins per day.
    pub fn add(&mut self, n: u64, rent: Option<i64>) {
        self.count = self.count.saturating_add(n);
        if n == 0 {
            return;
        }
        if let Some(rent) = rent {
            self.min = Some(self.min.map_or(rent, |lo| lo.min(rent)));
            self.max = Some(self.max.map_or(rent, |hi| hi.max(rent)));
        }
    }
}

/// Object key of the city index.
pub const INDEX_KEY: &str = "snap/index.json";

/// Object key of the content-hash manifest.
pub const HASH_KEY: &str = "snap/.hashes.json";

/// Object key of a city snapshot.
#[must_use]
pub fn city_key(city_id: i64) -> String {
    format!("snap/city/{city_id}.json")
}

/// Object key of a z14 tile.
#[must_use]
pub fn tile_key(x: u32, y: u32) -> String {
    format!("snap/tiles/14/{x}/{y}.json")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn city_and_tile_round_trip() {
        let hour = DateTime::parse_from_rfc3339("2026-12-10T21:00:00Z")
            .expect("hour")
            .with_timezone(&Utc);
        let city = CityFile {
            city_id: 1_244_004,
            hour,
            rules: Rules {
                property_tax_rate: 0.006,
                sales_tax_rate: 0.08,
                zoning: serde_json::json!({}),
                inactivity_n: 5,
                budget: serde_json::json!({"buses": 0.34, "parks": 0.33, "roads": 0.33}),
            },
            members: 2,
            council: vec!["Sunny Bear".to_owned()],
            npc_council: true,
            metrics: CityMetrics {
                members: 2,
                avatars_present: 1,
                ..CityMetrics::default()
            },
            events_24h: vec![PublicEvent {
                kind: "bankrupt".to_owned(),
                plot: Some("w24435121".to_owned()),
                time: hour,
            }],
        };
        let encoded = serde_json::to_string(&city).expect("encode city");
        let decoded: CityFile = serde_json::from_str(&encoded).expect("decode city");
        assert_eq!(decoded, city);
        assert!(encoded.contains("\"npc_council\":true"));
        assert!(encoded.contains("\"type\":0"));

        let mut plots = BTreeMap::new();
        plots.insert(
            "w1".to_owned(),
            PlotSnap {
                s: PlotLayerStatus::Owned,
                o: Some("Sunny Bear".to_owned()),
                oid: Some("00000000-0000-7000-8000-000000000018".to_owned()),
                b: Some("cafe".to_owned()),
                r: Some(5_000),
                v: Some(1),
                fs: None,
                c: [19.0, 47.5],
                g: vec![[19.0, 47.5], [19.000_1, 47.5], [19.0, 47.5]],
                h: Some(12.0),
            },
        );
        let tile = TileFile {
            hour,
            plots,
            rentals: RentalsSnap {
                count: 3,
                min: Some(4_000),
                max: Some(5_000),
            },
        };
        let encoded = serde_json::to_vec(&tile).expect("encode tile");
        let decoded: TileFile = serde_json::from_slice(&encoded).expect("decode tile");
        assert_eq!(decoded, tile);
        let text = String::from_utf8(encoded).expect("utf8");
        assert!(text.contains("\"s\":\"owned\""));
        assert!(text.contains("\"b\":\"cafe\""));
        assert!(text.contains("\"rentals\""));
    }

    #[test]
    fn optional_plot_fields_are_omitted() {
        let plot = PlotSnap {
            s: PlotLayerStatus::Landmark,
            o: None,
            oid: None,
            b: None,
            r: None,
            v: None,
            fs: None,
            c: [0.0, 0.0],
            g: vec![],
            h: None,
        };
        let text = serde_json::to_string(&plot).expect("encode");
        assert_eq!(text, "{\"s\":\"landmark\",\"c\":[0.0,0.0],\"g\":[]}");
    }
}
