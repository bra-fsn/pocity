//! Read-only queries against the `registry` schema.
//!
//! None of these functions lock rows. The game never writes this schema.

use crate::encode::row;
use serde_json::Value;
use terra_core::domain::{BusinessCategory, CityId, CivicKind, PlotId, PlotKind, PoiId};

use crate::Tx;
use crate::error::{DbError, map_sql};
use crate::geo::BBox;

/// One `registry.buildings` row, with the centroid as longitude and latitude.
///
/// The footprint itself is [`building_geom`].
#[derive(Debug, Clone)]
pub struct Building {
    /// Column `plot_id`.
    pub plot_id: PlotId,
    /// Column `city_id`. Null when the centroid is outside every city.
    pub city_id: Option<CityId>,
    /// Column `kind`.
    pub kind: PlotKind,
    /// Column `area_m2`, geodesic footprint area.
    pub area_m2: f32,
    /// Column `height_m`.
    pub height_m: Option<f32>,
    /// Column `levels`.
    pub levels: Option<i16>,
    /// Column `address`.
    pub address: Option<String>,
    /// Column `slope_deg`.
    pub slope_deg: Option<f32>,
    /// Column `buildable`.
    pub buildable: Option<bool>,
    /// Column `category`.
    pub category: Option<BusinessCategory>,
    /// Column `civic_kind`.
    pub civic_kind: Option<CivicKind>,
    /// Column `building_tag`.
    pub building_tag: Option<String>,
    /// Column `landuse`.
    pub landuse: Option<String>,
    /// Centroid longitude, degrees.
    pub lon: f64,
    /// Centroid latitude, degrees.
    pub lat: f64,
}

row!(Building {
    plot_id,
    city_id,
    kind,
    area_m2,
    height_m,
    levels,
    address,
    slope_deg,
    buildable,
    category,
    civic_kind,
    building_tag,
    landuse,
    lon,
    lat
});

/// One `registry.cities` row.
#[derive(Debug, Clone)]
pub struct City {
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `name`.
    pub name: String,
    /// Column `names`.
    pub names: Value,
    /// Column `country`, trimmed.
    pub country: String,
    /// Column `tz`, an IANA name.
    pub tz: String,
    /// Column `admin_level`.
    pub admin_level: i16,
    /// Column `population`.
    pub population: Option<i32>,
    /// Centre longitude.
    pub lon: f64,
    /// Centre latitude.
    pub lat: f64,
    /// Geodesic area of `geom`, in square kilometres.
    pub area_km2: f64,
}

row!(CitySize {
    population,
    area_km2
});

row!(City {
    city_id,
    name,
    names,
    country,
    tz,
    admin_level,
    population,
    lon,
    lat,
    area_km2
});

/// Population and area used for `size_factor`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CitySize {
    /// Column `population`. Null when OSM has no tag.
    pub population: Option<i32>,
    /// Geodesic area in square kilometres.
    pub area_km2: f64,
}

impl CitySize {
    /// Tagged population, or `area_km2 * 1000` capped at `2_000_000`.
    #[must_use]
    pub fn effective_population(self) -> i64 {
        if let Some(population) = self.population {
            return i64::from(population.max(0));
        }
        if !self.area_km2.is_finite() || self.area_km2 <= 0.0 {
            return 0;
        }
        let capped = (self.area_km2 * 1000.0).min(2_000_000.0);
        floor_population(capped)
    }
}

fn floor_population(value: f64) -> i64 {
    let whole = value.floor();
    if whole <= 0.0 {
        return 0;
    }
    // `capped` is at most 2_000_000, which is an exact `f64` and fits in `i64`.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        whole as i64
    }
}

/// One `registry.pois` row.
#[derive(Debug, Clone)]
pub struct Poi {
    /// Column `poi_id`.
    pub poi_id: PoiId,
    /// Column `plot_id`.
    pub plot_id: Option<PlotId>,
    /// Column `name`.
    pub name: Option<String>,
    /// Column `names`.
    pub names: Value,
    /// Column `osm_key`.
    pub osm_key: String,
    /// Column `osm_value`.
    pub osm_value: String,
    /// Column `category`.
    pub category: Option<BusinessCategory>,
    /// Column `civic_kind`.
    pub civic_kind: Option<CivicKind>,
    /// Longitude of `geom`.
    pub lon: f64,
    /// Latitude of `geom`.
    pub lat: f64,
}

row!(Poi {
    poi_id,
    plot_id,
    name,
    names,
    osm_key,
    osm_value,
    category,
    civic_kind,
    lon,
    lat
});

/// A POI inside a search radius, nearest first.
#[derive(Debug, Clone)]
pub struct PoiNear {
    /// Column `poi_id`.
    pub poi_id: PoiId,
    /// Column `plot_id`.
    pub plot_id: Option<PlotId>,
    /// Column `name`.
    pub name: Option<String>,
    /// Column `category`.
    pub category: Option<BusinessCategory>,
    /// Column `civic_kind`.
    pub civic_kind: Option<CivicKind>,
    /// Distance from the query point, in metres.
    pub dist_m: f64,
    /// Longitude.
    pub lon: f64,
    /// Latitude.
    pub lat: f64,
}

row!(PoiNear {
    poi_id,
    plot_id,
    name,
    category,
    civic_kind,
    dist_m,
    lon,
    lat
});

/// The office workplace: a commercial or mixed building with no shop POI.
#[derive(Debug, Clone)]
pub struct Office {
    /// Column `plot_id`.
    pub plot_id: PlotId,
    /// Column `address`.
    pub address: Option<String>,
    /// Column `city_id`.
    pub city_id: Option<CityId>,
    /// Distance from the home point, in metres.
    pub dist_m: f64,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
}

row!(Office {
    plot_id,
    address,
    city_id,
    dist_m,
    lon,
    lat
});

/// Categories and civic kinds accepted by [`pois_near`].
///
/// An empty filter matches nothing, so a caller cannot accidentally read
/// every POI in range.
#[derive(Debug, Clone, Copy)]
pub struct PoiFilter<'a> {
    /// `registry.pois.category` values.
    pub categories: &'a [BusinessCategory],
    /// `registry.pois.civic_kind` values.
    pub civic_kinds: &'a [CivicKind],
}

pub(crate) const BUILDING_COLS: &str = "\
plot_id, city_id, kind, area_m2, height_m, levels, address, slope_deg, buildable,
category, civic_kind, building_tag, landuse,
ST_X(centroid)::float8 AS lon, ST_Y(centroid)::float8 AS lat";

const CITY_COLS: &str = "\
city_id, name, names, rtrim(country::text) AS country, tz, admin_level, population,
ST_X(center)::float8 AS lon, ST_Y(center)::float8 AS lat,
ST_Area(geom::geography) / 1000000.0 AS area_km2";

/// One building by id.
///
/// Reads `registry.buildings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn building(tx: &mut Tx<'_>, plot_id: &PlotId) -> Result<Option<Building>, DbError> {
    crate::encode::query_as::<Building>(&format!(
        "select {BUILDING_COLS} from registry.buildings where plot_id = $1"
    ))
    .bind(plot_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Footprint as a `GeoJSON` geometry.
///
/// Reads `registry.buildings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn building_geom(tx: &mut Tx<'_>, plot_id: &PlotId) -> Result<Option<Value>, DbError> {
    crate::encode::query_scalar(
        "select ST_AsGeoJSON(geom)::jsonb from registry.buildings where plot_id = $1",
    )
    .bind(plot_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Building whose footprint contains the point. The smallest area wins.
///
/// Reads `registry.buildings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn building_at(tx: &mut Tx<'_>, lon: f64, lat: f64) -> Result<Option<Building>, DbError> {
    crate::encode::query_as::<Building>(&format!(
        "select {BUILDING_COLS}
         from registry.buildings
         where ST_Contains(geom, ST_SetSRID(ST_MakePoint($1, $2), 4326))
         order by area_m2 asc
         limit 1"
    ))
    .bind(lon)
    .bind(lat)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Buildings whose centroid lies in `bbox`, up to `limit`.
///
/// Reads `registry.buildings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("limit")` when `limit` is negative, and
/// [`DbError::Sql`] on a read failure.
pub async fn buildings_in_bbox(
    tx: &mut Tx<'_>,
    bbox: BBox,
    limit: i64,
) -> Result<Vec<Building>, DbError> {
    let limit = crate::error::nonneg_limit(limit)?;
    crate::encode::query_as::<Building>(&format!(
        "select {BUILDING_COLS}
         from registry.buildings
         where centroid && ST_MakeEnvelope($1, $2, $3, $4, 4326)
         order by area_m2 asc
         limit $5"
    ))
    .bind(bbox.west)
    .bind(bbox.south)
    .bind(bbox.east)
    .bind(bbox.north)
    .bind(limit)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// POIs matched to a building.
///
/// Reads `registry.pois`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn pois_for_plot(tx: &mut Tx<'_>, plot_id: &PlotId) -> Result<Vec<Poi>, DbError> {
    crate::encode::query_as(
        "select poi_id, plot_id, name, names, osm_key, osm_value, category, civic_kind,
                ST_X(geom)::float8 as lon, ST_Y(geom)::float8 as lat
         from registry.pois
         where plot_id = $1
         order by poi_id",
    )
    .bind(plot_id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// POIs within `radius_m` of the point, nearest first.
///
/// Reads `registry.pois`. Uses `ST_DWithin` on geography. Does not lock.
/// An empty [`PoiFilter`] returns an empty list.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when `radius_m` is negative or `limit` is
/// negative, and [`DbError::Sql`] on a read failure.
pub async fn pois_near(
    tx: &mut Tx<'_>,
    lon: f64,
    lat: f64,
    radius_m: f64,
    filter: PoiFilter<'_>,
    limit: i64,
) -> Result<Vec<PoiNear>, DbError> {
    if radius_m < 0.0 {
        return Err(DbError::Constraint("radius".to_owned()));
    }
    let limit = crate::error::nonneg_limit(limit)?;
    if filter.categories.is_empty() && filter.civic_kinds.is_empty() {
        return Ok(Vec::new());
    }
    let categories: Vec<String> = filter
        .categories
        .iter()
        .map(|c| c.as_str().to_owned())
        .collect();
    let civic: Vec<String> = filter
        .civic_kinds
        .iter()
        .map(|k| k.as_str().to_owned())
        .collect();
    crate::encode::query_as(
        "select poi_id, plot_id, name, category, civic_kind,
                ST_Distance(
                    geom::geography,
                    ST_SetSRID(ST_MakePoint($1, $2), 4326)::geography
                ) as dist_m,
                ST_X(geom)::float8 as lon,
                ST_Y(geom)::float8 as lat
         from registry.pois
         where ST_DWithin(
                 geom::geography,
                 ST_SetSRID(ST_MakePoint($1, $2), 4326)::geography,
                 $3
               )
           and (category = any($4) or civic_kind = any($5))
         order by geom::geography <-> ST_SetSRID(ST_MakePoint($1, $2), 4326)::geography
         limit $6",
    )
    .bind(lon)
    .bind(lat)
    .bind(radius_m)
    .bind(&categories)
    .bind(&civic)
    .bind(limit)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// One city by id.
///
/// Reads `registry.cities`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn city(tx: &mut Tx<'_>, city_id: CityId) -> Result<Option<City>, DbError> {
    crate::encode::query_as::<City>(&format!(
        "select {CITY_COLS} from registry.cities where city_id = $1"
    ))
    .bind(city_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// City whose boundary contains the point. The smallest area wins.
///
/// Reads `registry.cities`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn city_at(tx: &mut Tx<'_>, lon: f64, lat: f64) -> Result<Option<City>, DbError> {
    crate::encode::query_as::<City>(&format!(
        "select {CITY_COLS}
         from registry.cities
         where ST_Contains(geom, ST_SetSRID(ST_MakePoint($1, $2), 4326))
         order by ST_Area(geom) asc
         limit 1"
    ))
    .bind(lon)
    .bind(lat)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Nearest commercial or mixed building in the city with no shop POI and no
/// open player business.
///
/// Reads `registry.buildings`, `registry.pois`, and `game.businesses`. Does
/// not lock. Equal distances break on `hashtextextended(plot_id, seed)`.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn nearest_office(
    tx: &mut Tx<'_>,
    lon: f64,
    lat: f64,
    city_id: CityId,
    seed: i64,
) -> Result<Option<Office>, DbError> {
    crate::encode::query_as(
        "select b.plot_id, b.address, b.city_id,
                ST_Distance(
                    b.centroid::geography,
                    ST_SetSRID(ST_MakePoint($1, $2), 4326)::geography
                ) as dist_m,
                ST_X(b.centroid)::float8 as lon,
                ST_Y(b.centroid)::float8 as lat
         from registry.buildings as b
         where b.city_id = $3
           and b.kind in ('commercial', 'mixed')
           and not exists (
               select 1 from registry.pois as p
               where p.plot_id = b.plot_id and p.category is not null
           )
           and not exists (
               select 1 from game.businesses as z
               where z.plot_id = b.plot_id and z.status = 'open'
           )
         order by b.centroid::geography <-> ST_SetSRID(ST_MakePoint($1, $2), 4326)::geography,
                  hashtextextended(b.plot_id, $4)
         limit 1",
    )
    .bind(lon)
    .bind(lat)
    .bind(city_id)
    .bind(seed)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Tagged population and geodesic area.
///
/// Reads `registry.cities`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure. A missing city is `Ok(None)`.
pub async fn city_population_and_area(
    tx: &mut Tx<'_>,
    city_id: CityId,
) -> Result<Option<CitySize>, DbError> {
    crate::encode::query_as(
        "select population, ST_Area(geom::geography) / 1000000.0 as area_km2
         from registry.cities
         where city_id = $1",
    )
    .bind(city_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// City geometry as `GeoJSON`, for hazard intersection.
///
/// Reads `registry.cities`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn city_geom(tx: &mut Tx<'_>, city_id: CityId) -> Result<Option<Value>, DbError> {
    crate::encode::query_scalar(
        "select ST_AsGeoJSON(geom)::jsonb from registry.cities where city_id = $1",
    )
    .bind(city_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// One POI by id.
///
/// Reads `registry.pois`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn poi(tx: &mut Tx<'_>, poi_id: &PoiId) -> Result<Option<Poi>, DbError> {
    crate::encode::query_as(
        "select poi_id, plot_id, name, names, osm_key, osm_value, category, civic_kind,
                ST_X(geom)::float8 as lon, ST_Y(geom)::float8 as lat
         from registry.pois
         where poi_id = $1",
    )
    .bind(poi_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// The eight POIs nearest the point that match the filter, with no radius.
///
/// Reads `registry.pois`. Ordered by distance from the point. An empty
/// [`PoiFilter`] returns an empty list. The caller breaks distance ties with
/// the plot seed (domain contract), so it needs the candidates, not one row.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn nearest_pois(
    tx: &mut Tx<'_>,
    lon: f64,
    lat: f64,
    filter: PoiFilter<'_>,
) -> Result<Vec<PoiNear>, DbError> {
    if filter.categories.is_empty() && filter.civic_kinds.is_empty() {
        return Ok(Vec::new());
    }
    let categories: Vec<String> = filter
        .categories
        .iter()
        .map(|c| c.as_str().to_owned())
        .collect();
    let civic: Vec<String> = filter
        .civic_kinds
        .iter()
        .map(|k| k.as_str().to_owned())
        .collect();
    crate::encode::query_as(
        "select poi_id, plot_id, name, category, civic_kind,
                ST_Distance(
                    geom::geography,
                    ST_SetSRID(ST_MakePoint($1, $2), 4326)::geography
                ) as dist_m,
                ST_X(geom)::float8 as lon,
                ST_Y(geom)::float8 as lat
         from registry.pois
         where category = any($3) or civic_kind = any($4)
         order by geom <-> ST_SetSRID(ST_MakePoint($1, $2), 4326)
         limit 8",
    )
    .bind(lon)
    .bind(lat)
    .bind(&categories)
    .bind(&civic)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// The eight commercial or mixed buildings in the city with no shop POI that
/// lie nearest the point, for onboarding's workplace pick.
///
/// Reads `registry.buildings` and `registry.pois`. Unlike [`nearest_office`]
/// this does not skip buildings that already host a player business, and it
/// leaves ties to the caller, which breaks them with the plot seed.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn office_candidates(
    tx: &mut Tx<'_>,
    lon: f64,
    lat: f64,
    city_id: CityId,
) -> Result<Vec<Office>, DbError> {
    crate::encode::query_as(
        "select b.plot_id, b.address, b.city_id,
                ST_Distance(
                    b.centroid::geography,
                    ST_SetSRID(ST_MakePoint($1, $2), 4326)::geography
                ) as dist_m,
                ST_X(b.centroid)::float8 as lon,
                ST_Y(b.centroid)::float8 as lat
         from registry.buildings as b
         where b.city_id = $3
           and b.kind in ('commercial', 'mixed')
           and not exists (
               select 1 from registry.pois as p
               where p.plot_id = b.plot_id and p.category is not null
           )
         order by b.centroid <-> ST_SetSRID(ST_MakePoint($1, $2), 4326)
         limit 8",
    )
    .bind(lon)
    .bind(lat)
    .bind(city_id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

#[cfg(test)]
mod tests {
    use super::CitySize;

    #[test]
    fn missing_population_uses_area_and_the_cap() {
        let tagged = CitySize {
            population: Some(12_000),
            area_km2: 50.0,
        };
        assert_eq!(tagged.effective_population(), 12_000);
        let from_area = CitySize {
            population: None,
            area_km2: 12.5,
        };
        assert_eq!(from_area.effective_population(), 12_500);
        let huge = CitySize {
            population: None,
            area_km2: 9_000.0,
        };
        assert_eq!(huge.effective_population(), 2_000_000);
        let empty = CitySize {
            population: None,
            area_km2: 0.0,
        };
        assert_eq!(empty.effective_population(), 0);
    }
}
