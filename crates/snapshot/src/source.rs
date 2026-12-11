//! Read models the publisher asks for.
//!
//! The production implementation is [`crate::queries::Db`], which reads
//! through `terra_db::snapshot`.

use std::future::Future;

use chrono::{DateTime, Utc};
use serde_json::Value;
use terra_core::reality::RealitySnapshot;

use crate::tiles::Tile;

/// A city the index should list.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveCity {
    /// Registry city id.
    pub city_id: i64,
    /// Local name.
    pub name: String,
    /// Member count, or 0 when the city has no state row.
    pub members: i64,
    /// Centre longitude.
    pub lon: f64,
    /// Centre latitude.
    pub lat: f64,
}

/// Registry city plus the optional game state used to build a snapshot.
#[derive(Debug, Clone)]
pub struct CityRecord {
    /// Registry city id.
    pub city_id: i64,
    /// Local name.
    pub name: String,
    /// IANA time zone.
    pub tz: String,
    /// ISO country code.
    pub country: String,
    /// Centre longitude.
    pub lon: f64,
    /// Centre latitude.
    pub lat: f64,
    /// OSM population, when the tag was set.
    pub population: Option<i32>,
    /// Geodesic area in square kilometres.
    pub area_km2: f64,
    /// Game state, when the city has been touched.
    pub state: Option<CityStateRow>,
    /// Latest `city_hourly.metrics` document.
    pub metrics: Option<Value>,
    /// Hour of [`Self::metrics`].
    pub metrics_hour: Option<DateTime<Utc>>,
    /// Council display names.
    pub council: Vec<String>,
}

/// `game.city_state` columns the snapshot publishes.
#[derive(Debug, Clone)]
pub struct CityStateRow {
    /// Member count.
    pub members: i32,
    /// Property tax per year.
    pub property_tax_rate: f64,
    /// Sales tax.
    pub sales_tax_rate: f64,
    /// Zoning document.
    pub zoning: Value,
    /// Inactivity lever.
    pub inactivity_n: i16,
    /// NPC council flag.
    pub npc_council: bool,
    /// Budget shares.
    pub budget: Value,
    /// Price index.
    pub price_index: f64,
    /// Wage index.
    pub wage_index: f64,
    /// Vacancy rate.
    pub vacancy_rate: f64,
}

/// A holding inside a tile.
#[derive(Debug, Clone)]
pub struct GamePlot {
    /// Plot id.
    pub plot_id: String,
    /// Holding status text.
    pub status: String,
    /// Owner account, when the holding has one.
    pub owner: Option<String>,
    /// Owner display name.
    pub display_name: Option<String>,
    /// Open business category.
    pub category: Option<String>,
    /// Fire-sale price, centi-coins.
    pub fire_sale_price: Option<i64>,
    /// Height in metres.
    pub height_m: Option<f64>,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
    /// Simplified outer ring.
    pub ring: Vec<[f64; 2]>,
    /// Listed player rents, centi-coins, one entry per unit.
    pub listed_rents: Vec<i64>,
}

/// An NPC residential or mixed building.
#[derive(Debug, Clone)]
pub struct NpcBuilding {
    /// Plot id.
    pub plot_id: String,
    /// Footprint area in square metres.
    pub area_m2: f64,
    /// Floor count, at least 1.
    pub levels: i16,
    /// `PlotKind` text.
    pub kind: String,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
    /// Building height in metres, when the registry has one.
    pub height_m: Option<f64>,
    /// Ground slope in degrees, when the registry has one.
    pub slope_deg: Option<f64>,
}

/// Database reads. Methods match the T10 `snapshot::*` queries the publisher needs.
pub trait SnapshotSource: Send + Sync {
    /// Active cities for `snap/index.json`.
    fn active_cities(&self) -> impl Future<Output = anyhow::Result<Vec<ActiveCity>>> + Send;

    /// One city, or `None` when the registry has no such id.
    fn city(&self, city_id: i64)
    -> impl Future<Output = anyhow::Result<Option<CityRecord>>> + Send;

    /// Tiles that contain a holding, business, or rental in `city_id`.
    fn tiles_with_game_rows(
        &self,
        city_id: i64,
    ) -> impl Future<Output = anyhow::Result<Vec<Tile>>> + Send;

    /// Holdings whose centroid is in `tile`.
    fn game_plots_in_tile(
        &self,
        tile: Tile,
    ) -> impl Future<Output = anyhow::Result<Vec<GamePlot>>> + Send;

    /// NPC residential and mixed buildings in `tile`, at most `limit`.
    fn residential_buildings_in_tile(
        &self,
        tile: Tile,
        limit: i64,
    ) -> impl Future<Output = anyhow::Result<Vec<NpcBuilding>>> + Send;

    /// Registry or frozen centroid of `plot_id`.
    fn centroid(
        &self,
        plot_id: &str,
    ) -> impl Future<Output = anyhow::Result<Option<(f64, f64)>>> + Send;

    /// Latest reality snapshot for `country`.
    fn reality(
        &self,
        country: &str,
    ) -> impl Future<Output = anyhow::Result<Option<RealitySnapshot>>> + Send;
}
