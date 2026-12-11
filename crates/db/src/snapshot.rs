//! Plot rows for the public z14 tile snapshots.
//!
//! Tile indexes match `web/js/coords.js` at zoom 14: `floor` of
//! `lonToTileX` / `latToTileY`. A point on a shared edge belongs to the tile
//! whose index is that floor.

use crate::encode::row;
use serde_json::Value;
use sqlx::Row;
use terra_core::domain::{
    AccountId, BusinessCategory, CityId, Coins, PlotId, PlotKind, PlotStatus,
};

use crate::Tx;
use crate::error::{DbError, map_sql, nonneg_limit};

/// Zoom of the snapshot tiles.
pub const TILE_ZOOM: i32 = 14;

/// Tiles along one axis at [`TILE_ZOOM`].
pub const TILE_COUNT: i32 = 16_384;

/// One plot that has a holding, a business, or a live rental in a tile.
#[derive(Debug, Clone)]
pub struct TilePlot {
    /// Building id.
    pub plot_id: PlotId,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
    /// Simplified outer ring as `[[lon, lat], ...]`, at most 64 points.
    pub ring: Value,
    /// `registry.buildings.height_m`.
    pub height_m: Option<f32>,
    /// Holding owner, when the plot is held.
    pub owner: Option<AccountId>,
    /// Owner display name.
    pub owner_display_name: Option<String>,
    /// Holding status. Null when the plot has a business or rental but no holding.
    pub status: Option<PlotStatus>,
    /// Holding `frozen`, or false when the plot is not held or the column is absent.
    pub frozen: bool,
    /// Holding `fire_sale_price`.
    pub fire_sale_price: Option<Coins>,
    /// Category of the earliest open player business, else any business on the plot.
    pub business_category: Option<BusinessCategory>,
    /// Listed player rental units on the plot.
    pub listed_count: i64,
    /// Lowest listed rent.
    pub listed_min_rent: Option<Coins>,
    /// Highest listed rent.
    pub listed_max_rent: Option<Coins>,
}

row!(TilePlot {
    plot_id,
    lon,
    lat,
    ring,
    height_m,
    owner,
    owner_display_name,
    status,
    frozen,
    fire_sale_price,
    business_category,
    listed_count,
    listed_min_rent,
    listed_max_rent
});

/// A residential or mixed building, for the NPC vacancy summary.
#[derive(Debug, Clone)]
pub struct ResidentialBuilding {
    /// Building id.
    pub plot_id: PlotId,
    /// Column `area_m2`.
    pub area_m2: f32,
    /// Column `levels`.
    pub levels: Option<i16>,
    /// Column `city_id`.
    pub city_id: Option<CityId>,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
    /// Column `kind`.
    pub kind: PlotKind,
}

row!(ResidentialBuilding {
    plot_id,
    area_m2,
    levels,
    city_id,
    lon,
    lat,
    kind
});

/// A z14 tile that contains at least one game row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileXy {
    /// Column, matching `lonToTileX`.
    pub x: i32,
    /// Row, matching `latToTileY`. North is smaller.
    pub y: i32,
}

row!(TileXy { x, y });

/// Plots with a holding, a business, or a non-ended rental whose centroid is in the tile.
///
/// Reads `registry.buildings`, `game.holdings`, `game.businesses`, `game.rentals`,
/// and `game.accounts`. Does not lock. The outer ring is
/// `ST_SimplifyPreserveTopology` at about 1 metre, then subsampled to 64 points.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn game_plots_in_tile(tx: &mut Tx<'_>, x: i32, y: i32) -> Result<Vec<TilePlot>, DbError> {
    crate::encode::query_as(&format!(
        "with tile as (
             select $1::float8 as x, $2::float8 as y
         ),
         ids as (
             select h.plot_id from game.holdings as h
             join registry.buildings as b on b.plot_id = h.plot_id
             where {CENTROID_IN_TILE}
             union
             select z.plot_id from game.businesses as z
             join registry.buildings as b on b.plot_id = z.plot_id
             where {CENTROID_IN_TILE}
             union
             select r.plot_id from game.rentals as r
             join registry.buildings as b on b.plot_id = r.plot_id
             where r.status <> 'ended' and {CENTROID_IN_TILE}
         )
         select b.plot_id,
                ST_X(b.centroid)::float8 as lon,
                ST_Y(b.centroid)::float8 as lat,
                {RING_SQL} as ring,
                b.height_m,
                h.owner,
                a.display_name as owner_display_name,
                h.status,
                coalesce((to_jsonb(h) ->> 'frozen')::boolean, false) as frozen,
                h.fire_sale_price,
                biz.category as business_category,
                coalesce(listed.count, 0)::bigint as listed_count,
                listed.min_rent as listed_min_rent,
                listed.max_rent as listed_max_rent
         from ids
         join registry.buildings as b on b.plot_id = ids.plot_id
         left join game.holdings as h on h.plot_id = b.plot_id
         left join game.accounts as a on a.account_id = h.owner
         left join lateral (
             select category
             from game.businesses
             where plot_id = b.plot_id
             order by (status = 'open') desc, opened_at
             limit 1
         ) as biz on true
         left join lateral (
             select count(*)::bigint as count,
                    min(rent_per_day) as min_rent,
                    max(rent_per_day) as max_rent
             from game.rentals
             where plot_id = b.plot_id and status = 'listed'
         ) as listed on true
         order by b.plot_id"
    ))
    .bind(x)
    .bind(y)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Residential and mixed buildings whose centroid is in the tile.
///
/// Reads `registry.buildings`. Does not lock. Used for the NPC vacancy summary.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("limit")` when `limit` is negative.
pub async fn residential_buildings_in_tile(
    tx: &mut Tx<'_>,
    x: i32,
    y: i32,
    limit: i64,
) -> Result<Vec<ResidentialBuilding>, DbError> {
    let limit = nonneg_limit(limit)?;
    crate::encode::query_as(&format!(
        "select b.plot_id, b.area_m2, b.levels, b.city_id,
                ST_X(b.centroid)::float8 as lon,
                ST_Y(b.centroid)::float8 as lat,
                b.kind
         from registry.buildings as b
         where b.kind in ('residential', 'mixed')
           and {CENTROID_IN_TILE}
         order by b.area_m2 desc, b.plot_id
         limit $3"
    ))
    .bind(x)
    .bind(y)
    .bind(limit)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Distinct z14 tiles that contain a game row in the city.
///
/// Reads `game.holdings`, `game.businesses`, `game.rentals`, and
/// `registry.buildings`. Does not lock. Ended rentals are ignored. A building
/// missing from the registry is omitted, because it has no centroid.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn tiles_with_game_rows(
    tx: &mut Tx<'_>,
    city_id: CityId,
) -> Result<Vec<TileXy>, DbError> {
    crate::encode::query_as(
        "with plots as (
             select plot_id from game.holdings where city_id = $1
             union
             select plot_id from game.businesses where city_id = $1
             union
             select plot_id from game.rentals where city_id = $1 and status <> 'ended'
         )
         select distinct
             floor((ST_X(b.centroid) + 180.0) / 360.0 * 16384.0)::int as x,
             floor((
                 1.0 - ln(
                     (1.0 + sin(radians(lat))) / (1.0 - sin(radians(lat)))
                 ) / (2.0 * pi())
             ) / 2.0 * 16384.0)::int as y
         from plots as p
         join registry.buildings as b on b.plot_id = p.plot_id
         cross join lateral (
             select least(greatest(ST_Y(b.centroid), -85.05112878), 85.05112878) as lat
         ) as clamped
         where floor((ST_X(b.centroid) + 180.0) / 360.0 * 16384.0) between 0 and 16383",
    )
    .bind(city_id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// `$1` and `$2` are the tile's x and y. `b` is the building.
const CENTROID_IN_TILE: &str = "\
(ST_X(b.centroid) + 180.0) / 360.0 * 16384.0 >= $1::float8
and (ST_X(b.centroid) + 180.0) / 360.0 * 16384.0 < $1::float8 + 1
and (
    1.0 - ln(
        (1.0 + sin(radians(least(greatest(ST_Y(b.centroid), -85.05112878), 85.05112878))))
        / (1.0 - sin(radians(least(greatest(ST_Y(b.centroid), -85.05112878), 85.05112878))))
    ) / (2.0 * pi())
) / 2.0 * 16384.0 >= $2::float8
and (
    1.0 - ln(
        (1.0 + sin(radians(least(greatest(ST_Y(b.centroid), -85.05112878), 85.05112878))))
        / (1.0 - sin(radians(least(greatest(ST_Y(b.centroid), -85.05112878), 85.05112878))))
    ) / (2.0 * pi())
) / 2.0 * 16384.0 < $2::float8 + 1";

/// Simplified outer ring of `b.geom`, as a JSON array of `[lon, lat]`.
const RING_SQL: &str = "\
coalesce((
    with dumped as (
        select (ST_Dump(b.geom)).geom as poly
    ),
    largest as (
        select poly from dumped order by ST_Area(poly) desc limit 1
    ),
    simplified as (
        select ST_Transform(
            ST_SimplifyPreserveTopology(ST_Transform(ST_ExteriorRing(poly), 3857), 1.0),
            4326
        ) as line
        from largest
    ),
    pts as (
        select d.geom, d.path[1] as ord, count(*) over () as n
        from simplified, lateral ST_DumpPoints(simplified.line) as d
    )
    select jsonb_agg(jsonb_build_array(ST_X(pts.geom), ST_Y(pts.geom)) order by pts.ord)
    from pts
    where pts.n <= 64
       or pts.ord = 1
       or pts.ord = pts.n
       or ((pts.ord - 1) % greatest(1, ceil((pts.n - 1)::numeric / 63)::int)) = 0
), '[]'::jsonb)";

// ---------------------------------------------------------------------------
// Reads of the snapshot service (`terra-snapshot`), by bounding box.
// ---------------------------------------------------------------------------

/// An active city with its registry facts.
#[derive(Debug, Clone)]
pub struct ActiveCityRow {
    /// City id.
    pub city_id: i64,
    /// Name.
    pub name: String,
    /// `city_state.members`, zero when the city has no state.
    pub members: i32,
    /// Centre longitude.
    pub lon: f64,
    /// Centre latitude.
    pub lat: f64,
}

/// Active cities ordered by id.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn active_cities(tx: &mut Tx<'_>) -> Result<Vec<ActiveCityRow>, DbError> {
    let rows = sqlx::query(
        "select a.city_id, c.name, coalesce(s.members, 0)::int4 as members,
                ST_X(c.center)::float8 as lon, ST_Y(c.center)::float8 as lat
         from game.active_cities a
         join registry.cities c on c.city_id = a.city_id
         left join game.city_state s on s.city_id = a.city_id
         order by a.city_id",
    )
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok(ActiveCityRow {
                city_id: row.try_get("city_id").map_err(map_sql)?,
                name: row.try_get("name").map_err(map_sql)?,
                members: row.try_get("members").map_err(map_sql)?,
                lon: row.try_get("lon").map_err(map_sql)?,
                lat: row.try_get("lat").map_err(map_sql)?,
            })
        })
        .collect()
}

/// `city_state` columns of a [`CityFacts`].
#[derive(Debug, Clone)]
pub struct CityStateFacts {
    /// Members.
    pub members: i32,
    /// Property tax.
    pub property_tax_rate: f64,
    /// Sales tax.
    pub sales_tax_rate: f64,
    /// Zoning.
    pub zoning: serde_json::Value,
    /// Inactivity limit.
    pub inactivity_n: i16,
    /// NPC council.
    pub npc_council: bool,
    /// Budget.
    pub budget: serde_json::Value,
    /// Price index.
    pub price_index: f64,
    /// Wage index.
    pub wage_index: f64,
    /// Vacancy.
    pub vacancy_rate: f64,
}

/// A city with its latest hourly metrics.
#[derive(Debug, Clone)]
pub struct CityFacts {
    /// Name.
    pub name: String,
    /// Time zone.
    pub tz: String,
    /// Country, trimmed.
    pub country: String,
    /// Centre longitude.
    pub lon: f64,
    /// Centre latitude.
    pub lat: f64,
    /// Population.
    pub population: Option<i32>,
    /// Area in km2.
    pub area_km2: f64,
    /// State, when the city has one.
    pub state: Option<CityStateFacts>,
    /// Latest metrics.
    pub metrics: Option<serde_json::Value>,
    /// Hour of the latest metrics.
    pub metrics_hour: Option<chrono::DateTime<chrono::Utc>>,
    /// Council display names, by seniority.
    pub council: Vec<String>,
}

/// One city with state, latest metrics and council names.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn city_facts(tx: &mut Tx<'_>, city_id: i64) -> Result<Option<CityFacts>, DbError> {
    let Some(row) = sqlx::query(
        "select c.name, c.tz, c.country::text as country,
                ST_X(c.center)::float8 as lon, ST_Y(c.center)::float8 as lat,
                c.population, ST_Area(c.geom::geography) / 1000000.0 as area_km2,
                s.members, s.property_tax_rate, s.sales_tax_rate, s.zoning, s.inactivity_n,
                s.npc_council, s.budget, s.price_index, s.wage_index, s.vacancy_rate,
                h.hour as metrics_hour, h.metrics
         from registry.cities c
         left join game.city_state s on s.city_id = c.city_id
         left join lateral (
             select hour, metrics from game.city_hourly
             where city_id = c.city_id order by hour desc limit 1
         ) h on true
         where c.city_id = $1",
    )
    .bind(city_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?
    else {
        return Ok(None);
    };
    let empty = || serde_json::Value::Object(serde_json::Map::new());
    let state = match row.try_get::<Option<i32>, _>("members").map_err(map_sql)? {
        None => None,
        Some(members) => Some(CityStateFacts {
            members,
            property_tax_rate: row.try_get("property_tax_rate").map_err(map_sql)?,
            sales_tax_rate: row.try_get("sales_tax_rate").map_err(map_sql)?,
            zoning: row
                .try_get::<Option<serde_json::Value>, _>("zoning")
                .map_err(map_sql)?
                .unwrap_or_else(empty),
            inactivity_n: row.try_get("inactivity_n").map_err(map_sql)?,
            npc_council: row.try_get("npc_council").map_err(map_sql)?,
            budget: row
                .try_get::<Option<serde_json::Value>, _>("budget")
                .map_err(map_sql)?
                .unwrap_or_else(empty),
            price_index: row.try_get("price_index").map_err(map_sql)?,
            wage_index: row.try_get("wage_index").map_err(map_sql)?,
            vacancy_rate: row.try_get("vacancy_rate").map_err(map_sql)?,
        }),
    };
    let country: String = row.try_get("country").map_err(map_sql)?;
    let council = sqlx::query(
        "select a.display_name from game.council_members m
         join game.accounts a on a.account_id = m.account_id
         where m.city_id = $1 order by m.since, a.display_name",
    )
    .bind(city_id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?
    .iter()
    .map(|row| row.try_get("display_name").map_err(map_sql))
    .collect::<Result<Vec<String>, _>>()?;
    Ok(Some(CityFacts {
        name: row.try_get("name").map_err(map_sql)?,
        tz: row.try_get("tz").map_err(map_sql)?,
        country: country.trim().to_owned(),
        lon: row.try_get("lon").map_err(map_sql)?,
        lat: row.try_get("lat").map_err(map_sql)?,
        population: row.try_get("population").map_err(map_sql)?,
        area_km2: row.try_get("area_km2").map_err(map_sql)?,
        state,
        metrics: row.try_get("metrics").map_err(map_sql)?,
        metrics_hour: row.try_get("metrics_hour").map_err(map_sql)?,
        council,
    }))
}

/// Anchor points `(lon, lat)` of everything in the city that has a game row:
/// holdings, open businesses and live rentals.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn game_row_points(tx: &mut Tx<'_>, city_id: i64) -> Result<Vec<(f64, f64)>, DbError> {
    let rows = sqlx::query(
        "select ST_X(pt)::float8 as lon, ST_Y(pt)::float8 as lat
         from (
             select coalesce(b.centroid, ST_Centroid(h.geom_frozen)) as pt
             from game.holdings h
             left join registry.buildings b on b.plot_id = h.plot_id
             where h.city_id = $1
             union
             select b.centroid from game.businesses z
             join registry.buildings b on b.plot_id = z.plot_id
             where z.city_id = $1 and z.status <> 'closed'
             union
             select b.centroid from game.rentals r
             join registry.buildings b on b.plot_id = r.plot_id
             where r.city_id = $1 and r.status <> 'ended'
         ) points
         where pt is not null",
    )
    .bind(city_id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok((
                row.try_get("lon").map_err(map_sql)?,
                row.try_get("lat").map_err(map_sql)?,
            ))
        })
        .collect()
}

/// A game plot read by bounding box, with its outer ring as `GeoJSON` text.
#[derive(Debug, Clone)]
pub struct BoxPlot {
    /// Plot id.
    pub plot_id: String,
    /// Status.
    pub status: String,
    /// Owner.
    pub owner: Option<uuid::Uuid>,
    /// Owner display name.
    pub display_name: Option<String>,
    /// Fire-sale price.
    pub fire_sale_price: Option<i64>,
    /// Building height.
    pub height_m: Option<f64>,
    /// Anchor longitude.
    pub lon: f64,
    /// Anchor latitude.
    pub lat: f64,
    /// Category of the first open business.
    pub category: Option<String>,
    /// Listed rents, ascending.
    pub listed_rents: Vec<i64>,
    /// Outer ring as a `LineString` `GeoJSON` text, simplified.
    pub ring: Option<String>,
}

/// Game plots whose anchor lies in the box, with the ring simplified by
/// `simplify_degrees`.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn plots_in_box(
    tx: &mut Tx<'_>,
    west: f64,
    south: f64,
    east: f64,
    north: f64,
    simplify_degrees: f64,
) -> Result<Vec<BoxPlot>, DbError> {
    let rows = sqlx::query(
        "select h.plot_id, h.status, h.owner, a.display_name, h.fire_sale_price,
                b.height_m::float8 as height_m,
                ST_X(coalesce(b.centroid, ST_Centroid(h.geom_frozen)))::float8 as lon,
                ST_Y(coalesce(b.centroid, ST_Centroid(h.geom_frozen)))::float8 as lat,
                (select bz.category from game.businesses bz
                 where bz.plot_id = h.plot_id and bz.status = 'open'
                 order by bz.opened_at limit 1) as category,
                coalesce((select array_agg(r.rent_per_day order by r.rent_per_day)
                          from game.rentals r
                          where r.plot_id = h.plot_id and r.status = 'listed'
                            and r.landlord is not null), array[]::bigint[]) as listed_rents,
                (select ST_AsGeoJSON(ST_SimplifyPreserveTopology(ST_ExteriorRing(d.geom), $5))::text
                 from ST_Dump(ST_CollectionExtract(
                          ST_MakeValid(coalesce(h.geom_frozen, b.geom)), 3)) as d
                 order by ST_Area(d.geom) desc limit 1) as ring
         from game.holdings h
         left join registry.buildings b on b.plot_id = h.plot_id
         left join game.accounts a on a.account_id = h.owner
         where coalesce(b.centroid, ST_Centroid(h.geom_frozen))
               && ST_MakeEnvelope($1, $2, $3, $4, 4326)
         order by h.plot_id",
    )
    .bind(west)
    .bind(south)
    .bind(east)
    .bind(north)
    .bind(simplify_degrees)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok(BoxPlot {
                plot_id: row.try_get("plot_id").map_err(map_sql)?,
                status: row.try_get("status").map_err(map_sql)?,
                owner: row.try_get("owner").map_err(map_sql)?,
                display_name: row.try_get("display_name").map_err(map_sql)?,
                fire_sale_price: row.try_get("fire_sale_price").map_err(map_sql)?,
                height_m: row.try_get("height_m").map_err(map_sql)?,
                lon: row.try_get("lon").map_err(map_sql)?,
                lat: row.try_get("lat").map_err(map_sql)?,
                category: row.try_get("category").map_err(map_sql)?,
                listed_rents: row.try_get("listed_rents").map_err(map_sql)?,
                ring: row.try_get("ring").map_err(map_sql)?,
            })
        })
        .collect()
}

/// An NPC residential building read by bounding box.
#[derive(Debug, Clone)]
pub struct BoxBuilding {
    /// Plot id.
    pub plot_id: String,
    /// Footprint area.
    pub area_m2: f64,
    /// Levels.
    pub levels: i16,
    /// Kind.
    pub kind: String,
    /// Longitude.
    pub lon: f64,
    /// Latitude.
    pub lat: f64,
    /// Height.
    pub height_m: Option<f64>,
    /// Slope.
    pub slope_deg: Option<f64>,
}

/// Residential or mixed buildings with no holding, whose centroid lies in the box.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn residential_in_box(
    tx: &mut Tx<'_>,
    west: f64,
    south: f64,
    east: f64,
    north: f64,
    limit: i64,
) -> Result<Vec<BoxBuilding>, DbError> {
    let rows = sqlx::query(
        "select b.plot_id, b.area_m2::float8 as area_m2, coalesce(b.levels, 1)::int2 as levels,
                b.kind, ST_X(b.centroid)::float8 as lon, ST_Y(b.centroid)::float8 as lat,
                b.height_m::float8 as height_m, b.slope_deg::float8 as slope_deg
         from registry.buildings b
         left join game.holdings h on h.plot_id = b.plot_id
         where h.plot_id is null
           and b.kind in ('residential', 'mixed')
           and b.centroid && ST_MakeEnvelope($1, $2, $3, $4, 4326)
         limit $5",
    )
    .bind(west)
    .bind(south)
    .bind(east)
    .bind(north)
    .bind(limit)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok(BoxBuilding {
                plot_id: row.try_get("plot_id").map_err(map_sql)?,
                area_m2: row.try_get("area_m2").map_err(map_sql)?,
                levels: row.try_get("levels").map_err(map_sql)?,
                kind: row.try_get("kind").map_err(map_sql)?,
                lon: row.try_get("lon").map_err(map_sql)?,
                lat: row.try_get("lat").map_err(map_sql)?,
                height_m: row.try_get("height_m").map_err(map_sql)?,
                slope_deg: row.try_get("slope_deg").map_err(map_sql)?,
            })
        })
        .collect()
}

/// Centroid of a plot: the registry building first, then the frozen holding.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn plot_centroid(tx: &mut Tx<'_>, plot_id: &str) -> Result<Option<(f64, f64)>, DbError> {
    for sql in [
        "select ST_X(centroid)::float8 as lon, ST_Y(centroid)::float8 as lat
         from registry.buildings where plot_id = $1",
        "select ST_X(ST_Centroid(geom_frozen))::float8 as lon,
                ST_Y(ST_Centroid(geom_frozen))::float8 as lat
         from game.holdings where plot_id = $1",
    ] {
        let row = sqlx::query(sql)
            .bind(plot_id)
            .fetch_optional(tx.as_executor())
            .await
            .map_err(map_sql)?;
        if let Some(row) = row {
            let lon: Option<f64> = row.try_get("lon").map_err(map_sql)?;
            let lat: Option<f64> = row.try_get("lat").map_err(map_sql)?;
            if let (Some(lon), Some(lat)) = (lon, lat)
                && lon.is_finite()
                && lat.is_finite()
            {
                return Ok(Some((lon, lat)));
            }
        }
    }
    Ok(None)
}
