//! Reality snapshots and hazard footprints. The reality service writes them;
//! the tick reads them.

use crate::encode::row;
use chrono::{DateTime, Utc};
use serde_json::Value;
use terra_core::domain::HazardKind;

use crate::Tx;
use crate::error::{DbError, map_sql};

/// One `game.reality_snapshots` row.
#[derive(Debug, Clone)]
pub struct RealitySnapshot {
    /// Column `country`, trimmed.
    pub country: String,
    /// Column `version`.
    pub version: i32,
    /// Column `effective_at`.
    pub effective_at: DateTime<Utc>,
    /// Column `data`.
    pub data: Value,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(RealitySnapshot {
    country,
    version,
    effective_at,
    data,
    created_at
});

/// One `game.hazard_events` row. `geom` is `GeoJSON`.
#[derive(Debug, Clone)]
pub struct HazardEvent {
    /// Column `event_id`.
    pub event_id: String,
    /// Column `kind`.
    pub kind: HazardKind,
    /// Column `severity`.
    pub severity: f32,
    /// `geom` as `GeoJSON`.
    pub geom: Value,
    /// Column `starts_at`.
    pub starts_at: DateTime<Utc>,
    /// Column `source`.
    pub source: Value,
    /// Column `processed_at`.
    pub processed_at: Option<DateTime<Utc>>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(HazardEvent {
    event_id,
    kind,
    severity,
    geom,
    starts_at,
    source,
    processed_at,
    created_at
});

/// The highest version for a country.
///
/// Reads `game.reality_snapshots`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn latest_snapshot(
    tx: &mut Tx<'_>,
    country: &str,
) -> Result<Option<RealitySnapshot>, DbError> {
    crate::encode::query_as(
        "select rtrim(country::text) as country, version, effective_at, data, created_at
         from game.reality_snapshots
         where country = $1
         order by version desc
         limit 1",
    )
    .bind(country)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// One snapshot version.
///
/// Reads `game.reality_snapshots`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn snapshot(
    tx: &mut Tx<'_>,
    country: &str,
    version: i32,
) -> Result<Option<RealitySnapshot>, DbError> {
    crate::encode::query_as(
        "select rtrim(country::text) as country, version, effective_at, data, created_at
         from game.reality_snapshots
         where country = $1 and version = $2",
    )
    .bind(country)
    .bind(version)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Unprocessed hazards whose footprint intersects `city_geom` (`GeoJSON`).
///
/// Reads `game.hazard_events`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] when the geometry is invalid or the read fails.
pub async fn hazards_unprocessed_intersecting(
    tx: &mut Tx<'_>,
    city_geom: &Value,
) -> Result<Vec<HazardEvent>, DbError> {
    crate::encode::query_as(
        "select event_id, kind, severity, ST_AsGeoJSON(geom)::jsonb as geom,
                starts_at, source, processed_at, created_at
         from game.hazard_events
         where processed_at is null
           and ST_Intersects(geom, ST_SetSRID(ST_GeomFromGeoJSON($1::text), 4326))
         order by starts_at, event_id",
    )
    .bind(city_geom.to_string())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Sets `processed_at`. A second call keeps the first timestamp.
///
/// Writes `game.hazard_events`. Locks the event row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the event does not exist.
pub async fn mark_hazard_processed(
    tx: &mut Tx<'_>,
    event_id: &str,
    at: DateTime<Utc>,
) -> Result<(), DbError> {
    let result = crate::encode::query(
        "update game.hazard_events
         set processed_at = coalesce(processed_at, $2)
         where event_id = $1",
    )
    .bind(event_id)
    .bind(at)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if result.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}
