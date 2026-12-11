//! Business, avatar and bond statements with no counterpart in the shared
//! modules: the plot context join, the whole-avatar save, POIs with their city,
//! familiarity, stamps and friends.

use chrono::NaiveDate;
use serde_json::Value;
use sqlx::FromRow;
use uuid::Uuid;

use crate::error::map_sql as map_db;
use crate::{DbError, Tx};

/// A building joined with its city, zoning and holding.
#[derive(Debug, Clone, FromRow)]
pub struct PlotSql {
    pub plot_id: String,
    pub city_id: Option<i64>,
    pub kind: String,
    pub area_m2: f32,
    pub levels: Option<i16>,
    pub landuse: Option<String>,
    pub civic_kind: Option<String>,
    pub lon: f64,
    pub lat: f64,
    pub tz: Option<String>,
    pub zoning: Option<Value>,
    pub owner: Option<Uuid>,
    pub status: Option<String>,
    pub condition: Option<f32>,
    pub frozen: Option<bool>,
}

/// The plot a business would sit on.
pub async fn plot(tx: &mut Tx<'_>, id: &str) -> Result<Option<PlotSql>, DbError> {
    sqlx::query_as(
        "SELECT b.plot_id, b.city_id, b.kind, b.area_m2, b.levels, b.landuse, b.civic_kind,
                ST_X(b.centroid)::float8 AS lon, ST_Y(b.centroid)::float8 AS lat,
                c.tz, s.zoning, h.owner, h.status, h.condition,
                coalesce((to_jsonb(h) ->> 'frozen')::boolean, false) AS frozen
         FROM registry.buildings AS b
         LEFT JOIN registry.cities AS c ON c.city_id = b.city_id
         LEFT JOIN game.city_state AS s ON s.city_id = b.city_id
         LEFT JOIN game.holdings AS h ON h.plot_id = b.plot_id
         WHERE b.plot_id = $1",
    )
    .bind(id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_db)
}

/// All writable avatar columns.
#[derive(Debug, Clone)]
pub struct AvatarSave {
    pub account_id: Uuid,
    pub city_id: i64,
    pub lon: f64,
    pub lat: f64,
    pub housing: String,
    pub home_plot_id: Option<String>,
    pub needs: Value,
    pub profession: String,
    pub seniority: String,
    pub hours_worked: i32,
    pub training: Option<Value>,
    pub workplace_poi_id: Option<String>,
    pub workplace_business_id: Option<Uuid>,
    pub wage_override: Option<i64>,
    pub traits: Value,
    pub hobbies: Vec<String>,
    pub daily_budget: i64,
    pub travel: Option<Value>,
    pub activity: Value,
    pub spent_day: Option<NaiveDate>,
    pub spent_today: i64,
    pub nudges_today: i16,
}

/// Writes the avatar. Returns rows written.
pub async fn save_avatar(tx: &mut Tx<'_>, a: &AvatarSave) -> Result<u64, DbError> {
    let done = sqlx::query(
        "UPDATE game.avatars SET
            city_id = $2, lon = $3, lat = $4, housing = $5, home_plot_id = $6,
            needs = $7, profession = $8, seniority = $9, hours_worked = $10, training = $11,
            workplace_poi_id = $12, workplace_business_id = $13, wage_override = $14,
            traits = $15, hobbies = $16, daily_budget = $17, travel = $18, activity = $19,
            spent_day = coalesce($20, spent_day), spent_today = $21, nudges_today = $22
         WHERE account_id = $1",
    )
    .bind(a.account_id)
    .bind(a.city_id)
    .bind(a.lon)
    .bind(a.lat)
    .bind(&a.housing)
    .bind(a.home_plot_id.as_deref())
    .bind(&a.needs)
    .bind(&a.profession)
    .bind(&a.seniority)
    .bind(a.hours_worked)
    .bind(&a.training)
    .bind(a.workplace_poi_id.as_deref())
    .bind(a.workplace_business_id)
    .bind(a.wage_override)
    .bind(&a.traits)
    .bind(&a.hobbies)
    .bind(a.daily_budget)
    .bind(&a.travel)
    .bind(&a.activity)
    .bind(a.spent_day)
    .bind(a.spent_today)
    .bind(a.nudges_today)
    .execute(tx.as_executor())
    .await
    .map_err(map_db)?;
    Ok(done.rows_affected())
}

/// Accounts employed by a business.
pub async fn employees(tx: &mut Tx<'_>, id: Uuid) -> Result<Vec<Uuid>, DbError> {
    sqlx::query_scalar(
        "SELECT account_id FROM game.avatars WHERE workplace_business_id = $1 ORDER BY account_id",
    )
    .bind(id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_db)
}

/// A registry POI with the city that contains it.
#[derive(Debug, Clone, FromRow)]
pub struct PoiSql {
    pub poi_id: String,
    pub plot_id: Option<String>,
    pub name: Option<String>,
    pub category: Option<String>,
    pub civic_kind: Option<String>,
    pub lon: f64,
    pub lat: f64,
    pub city_id: Option<i64>,
}

const POI_SELECT: &str = "SELECT p.poi_id, p.plot_id, p.name, p.category, p.civic_kind,
        ST_X(p.geom)::float8 AS lon, ST_Y(p.geom)::float8 AS lat,
        (SELECT c.city_id FROM registry.cities AS c
         WHERE ST_Contains(c.geom, p.geom)
         ORDER BY ST_Area(c.geom) ASC LIMIT 1) AS city_id
 FROM registry.pois AS p";

/// POIs on a plot.
pub async fn pois_on_plot(tx: &mut Tx<'_>, plot: &str) -> Result<Vec<PoiSql>, DbError> {
    sqlx::query_as(&format!(
        "{POI_SELECT} WHERE p.plot_id = $1 ORDER BY p.poi_id"
    ))
    .bind(plot)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_db)
}

/// One POI by id.
pub async fn poi(tx: &mut Tx<'_>, id: &str) -> Result<Option<PoiSql>, DbError> {
    sqlx::query_as(&format!("{POI_SELECT} WHERE p.poi_id = $1"))
        .bind(id)
        .fetch_optional(tx.as_executor())
        .await
        .map_err(map_db)
}

/// Business POIs within `radius_m` metres, nearest first.
pub async fn pois_within(
    tx: &mut Tx<'_>,
    lon: f64,
    lat: f64,
    radius_m: f64,
) -> Result<Vec<PoiSql>, DbError> {
    sqlx::query_as(&format!(
        "{POI_SELECT}
         WHERE ST_DWithin(p.geom::geography,
                          ST_SetSRID(ST_MakePoint($1, $2), 4326)::geography, $3)
           AND (p.category IS NOT NULL OR p.civic_kind IS NOT NULL)
         ORDER BY p.geom::geography <-> ST_SetSRID(ST_MakePoint($1, $2), 4326)::geography
         LIMIT 500"
    ))
    .bind(lon)
    .bind(lat)
    .bind(radius_m)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_db)
}

/// POIs of a city, nearest its centre first.
pub async fn city_pois(tx: &mut Tx<'_>, city: i64) -> Result<Vec<PoiSql>, DbError> {
    sqlx::query_as(&format!(
        "{POI_SELECT}
         JOIN registry.cities AS home ON home.city_id = $1 AND ST_Contains(home.geom, p.geom)
         WHERE p.category IS NOT NULL OR p.civic_kind IS NOT NULL
         ORDER BY p.geom::geography <-> home.center::geography, p.poi_id
         LIMIT 500"
    ))
    .bind(city)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_db)
}

/// `(business_id, category, lon, lat)` of the open businesses of a city.
pub async fn open_businesses(
    tx: &mut Tx<'_>,
    city: i64,
) -> Result<Vec<(Uuid, String, f64, f64)>, DbError> {
    sqlx::query_as(
        "SELECT z.business_id, z.category,
                ST_X(b.centroid)::float8, ST_Y(b.centroid)::float8
         FROM game.businesses AS z
         JOIN registry.buildings AS b ON b.plot_id = z.plot_id
         WHERE z.city_id = $1 AND z.status = 'open'
         ORDER BY z.category, z.business_id",
    )
    .bind(city)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_db)
}

/// `(visits, level)` of an account at a place.
pub async fn visits(
    tx: &mut Tx<'_>,
    account: Uuid,
    place: &str,
) -> Result<Option<(i32, i16)>, DbError> {
    sqlx::query_as(
        "SELECT visits, level FROM game.place_familiarity WHERE account_id = $1 AND place_id = $2",
    )
    .bind(account)
    .bind(place)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_db)
}

/// `(place_id, visits, level)` of every place an account knows.
pub async fn places(tx: &mut Tx<'_>, account: Uuid) -> Result<Vec<(String, i32, i16)>, DbError> {
    sqlx::query_as(
        "SELECT place_id, visits, level FROM game.place_familiarity
         WHERE account_id = $1
         ORDER BY visits DESC, place_id",
    )
    .bind(account)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_db)
}

/// Stamps an account holds in a city.
pub async fn stamps(tx: &mut Tx<'_>, account: Uuid, city: i64) -> Result<Vec<String>, DbError> {
    sqlx::query_scalar(
        "SELECT stamp FROM game.stamps WHERE account_id = $1 AND city_id = $2 ORDER BY stamp",
    )
    .bind(account)
    .bind(city)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_db)
}

/// `(other, display_name, level, meets)` of an account's friends.
pub async fn friends(
    tx: &mut Tx<'_>,
    account: Uuid,
) -> Result<Vec<(Uuid, String, i16, i32)>, DbError> {
    sqlx::query_as(
        "SELECT other_id, display_name, level, meets
         FROM (
             SELECT CASE WHEN a = $1 THEN b ELSE a END AS other_id, level, meets
             FROM game.friendships
             WHERE (a = $1 OR b = $1) AND level >= 1
         ) AS pair
         JOIN game.accounts AS acc ON acc.account_id = pair.other_id
         ORDER BY level DESC, other_id",
    )
    .bind(account)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_db)
}
