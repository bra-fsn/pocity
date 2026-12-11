//! Production [`SnapshotSource`]: a pool plus `terra_db::snapshot` reads.
//!
//! No SQL lives here. Each call runs in its own read transaction. Geometry is
//! `GeoJSON`. The outer ring is simplified by about one metre and then capped
//! at 64 points.

use anyhow::Context;
use serde::Deserialize;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use terra_core::reality::RealitySnapshot;
use terra_db::snapshot as db;

use crate::source::{ActiveCity, CityRecord, CityStateRow, GamePlot, NpcBuilding, SnapshotSource};
use crate::tiles::{self, Tile};

/// Maximum NPC buildings read for one tile.
const RESIDENTIAL_LIMIT: i64 = 8_000;

/// About one metre, in degrees, for `ST_SimplifyPreserveTopology` on SRID 4326.
const SIMPLIFY_DEGREES: f64 = 1.0 / 111_320.0;

/// Application pool.
#[derive(Clone)]
pub struct Db {
    pool: PgPool,
}

impl Db {
    /// Connects to `url` with a small pool.
    ///
    /// # Errors
    ///
    /// Returns an error when Postgres rejects the connection.
    pub async fn connect(url: &str) -> anyhow::Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect(url)
            .await
            .context("connect database")?;
        Ok(Self { pool })
    }

    /// Pool used by the integration test to seed rows.
    #[must_use]
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    async fn read(&self) -> anyhow::Result<terra_db::Tx<'static>> {
        Ok(terra_db::Tx::from_transaction(self.pool.begin().await?))
    }
}

impl SnapshotSource for Db {
    async fn active_cities(&self) -> anyhow::Result<Vec<ActiveCity>> {
        let mut tx = self.read().await?;
        let rows = db::active_cities(&mut tx)
            .await
            .context("list active cities")?;
        tx.rollback().await?;
        Ok(rows
            .into_iter()
            .map(|row| ActiveCity {
                city_id: row.city_id,
                name: row.name,
                members: i64::from(row.members),
                lon: row.lon,
                lat: row.lat,
            })
            .collect())
    }

    async fn city(&self, city_id: i64) -> anyhow::Result<Option<CityRecord>> {
        let mut tx = self.read().await?;
        let found = db::city_facts(&mut tx, city_id)
            .await
            .context("load city")?;
        tx.rollback().await?;
        Ok(found.map(|row| CityRecord {
            city_id,
            name: row.name,
            tz: row.tz,
            country: row.country,
            lon: row.lon,
            lat: row.lat,
            population: row.population,
            area_km2: row.area_km2,
            state: row.state.map(|state| CityStateRow {
                members: state.members,
                property_tax_rate: state.property_tax_rate,
                sales_tax_rate: state.sales_tax_rate,
                zoning: state.zoning,
                inactivity_n: state.inactivity_n,
                npc_council: state.npc_council,
                budget: state.budget,
                price_index: state.price_index,
                wage_index: state.wage_index,
                vacancy_rate: state.vacancy_rate,
            }),
            metrics: row.metrics,
            metrics_hour: row.metrics_hour,
            council: row.council,
        }))
    }

    async fn tiles_with_game_rows(&self, city_id: i64) -> anyhow::Result<Vec<Tile>> {
        let mut tx = self.read().await?;
        let points = db::game_row_points(&mut tx, city_id)
            .await
            .context("list tiles with game rows")?;
        tx.rollback().await?;
        let mut found: Vec<Tile> = points
            .into_iter()
            .filter_map(|(lon, lat)| tiles::tile_of(lon, lat))
            .collect();
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }

    async fn game_plots_in_tile(&self, tile: Tile) -> anyhow::Result<Vec<GamePlot>> {
        let bounds = tiles::tile_bounds(tile);
        let pad = 1.0e-5;
        let mut tx = self.read().await?;
        let rows = db::plots_in_box(
            &mut tx,
            bounds.west - pad,
            bounds.south - pad,
            bounds.east + pad,
            bounds.north + pad,
            SIMPLIFY_DEGREES,
        )
        .await
        .context("load plots in tile")?;
        tx.rollback().await?;
        Ok(rows
            .into_iter()
            .filter(|row| tiles::contains(tile, row.lon, row.lat))
            .map(|row| GamePlot {
                plot_id: row.plot_id,
                status: row.status,
                owner: row.owner.map(|id| id.to_string()),
                display_name: row.display_name,
                category: row.category,
                fire_sale_price: row.fire_sale_price,
                height_m: row.height_m,
                lon: row.lon,
                lat: row.lat,
                ring: row.ring.map(|json| parse_ring(&json)).unwrap_or_default(),
                listed_rents: row.listed_rents,
            })
            .collect())
    }

    async fn residential_buildings_in_tile(
        &self,
        tile: Tile,
        limit: i64,
    ) -> anyhow::Result<Vec<NpcBuilding>> {
        let bounds = tiles::tile_bounds(tile);
        let pad = 1.0e-5;
        let cap = limit.clamp(1, RESIDENTIAL_LIMIT);
        let mut tx = self.read().await?;
        let rows = db::residential_in_box(
            &mut tx,
            bounds.west - pad,
            bounds.south - pad,
            bounds.east + pad,
            bounds.north + pad,
            cap,
        )
        .await
        .context("load residential buildings")?;
        tx.rollback().await?;
        if rows.len() == usize::try_from(cap).unwrap_or(usize::MAX) {
            tracing::warn!(
                tile_x = tile.x,
                tile_y = tile.y,
                cap,
                "residential tile hit the row cap"
            );
        }
        Ok(rows
            .into_iter()
            .filter(|row| tiles::contains(tile, row.lon, row.lat))
            .map(|row| NpcBuilding {
                plot_id: row.plot_id,
                area_m2: row.area_m2,
                levels: row.levels,
                kind: row.kind,
                lon: row.lon,
                lat: row.lat,
                height_m: row.height_m,
                slope_deg: row.slope_deg,
            })
            .collect())
    }

    async fn centroid(&self, plot_id: &str) -> anyhow::Result<Option<(f64, f64)>> {
        let mut tx = self.read().await?;
        let point = db::plot_centroid(&mut tx, plot_id)
            .await
            .context("load centroid")?;
        tx.rollback().await?;
        Ok(point)
    }

    async fn reality(&self, country: &str) -> anyhow::Result<Option<RealitySnapshot>> {
        let mut tx = self.read().await?;
        let data = terra_db::ticks::latest_reality(&mut tx, country)
            .await
            .context("load reality snapshot")?;
        tx.rollback().await?;
        let Some(data) = data else {
            return Ok(None);
        };
        match serde_json::from_value(data) {
            Ok(snapshot) => Ok(Some(snapshot)),
            Err(err) => {
                tracing::warn!(country, error = %err, "skipping reality snapshot");
                Ok(None)
            }
        }
    }
}

#[derive(Deserialize)]
struct GeoLine {
    coordinates: Vec<[f64; 2]>,
}

fn parse_ring(json: &str) -> Vec<[f64; 2]> {
    match serde_json::from_str::<GeoLine>(json) {
        Ok(line) => tiles::cap_ring(line.coordinates, 64),
        Err(err) => {
            tracing::warn!(error = %err, "skipping unreadable plot ring");
            Vec::new()
        }
    }
}
