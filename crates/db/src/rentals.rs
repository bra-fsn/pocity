//! Rental units. `area_m2` is the unit, not the whole building.

use crate::encode::row;
use chrono::{DateTime, Utc};
use terra_core::domain::{AccountId, CityId, Coins, PlotId, RentalId, RentalStatus};

use crate::Tx;
use crate::error::{DbError, map_sql, nonneg_limit};
use crate::geo::BBox;
use crate::holdings::reject_if_frozen;

/// One `game.rentals` row.
#[derive(Debug, Clone)]
pub struct Rental {
    /// Column `rental_id`.
    pub rental_id: RentalId,
    /// Column `plot_id`.
    pub plot_id: PlotId,
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `landlord`. Null for an NPC landlord.
    pub landlord: Option<AccountId>,
    /// Column `tenant`.
    pub tenant: Option<AccountId>,
    /// Column `tenant_npc`.
    pub tenant_npc: bool,
    /// Column `rent_per_day`.
    pub rent_per_day: Coins,
    /// Column `area_m2`, the unit area.
    pub area_m2: f32,
    /// Column `status`.
    pub status: RentalStatus,
    /// Column `started_at`.
    pub started_at: Option<DateTime<Utc>>,
    /// Column `ended_at`.
    pub ended_at: Option<DateTime<Utc>>,
    /// Column `unit_no`.
    pub unit_no: i16,
    /// Column `failed_days`.
    pub failed_days: i16,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(Rental {
    rental_id,
    plot_id,
    city_id,
    landlord,
    tenant,
    tenant_npc,
    rent_per_day,
    area_m2,
    status,
    started_at,
    ended_at,
    unit_no,
    failed_days,
    created_at
});

/// A listed unit with its building centroid.
#[derive(Debug, Clone)]
pub struct ListedRental {
    /// The rental row.
    pub rental: Rental,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
}

impl<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> for ListedRental {
    fn from_row(row: &'r sqlx::postgres::PgRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            rental: sqlx::FromRow::from_row(row)?,
            lon: crate::encode::Col::col(row, "lon")?,
            lat: crate::encode::Col::col(row, "lat")?,
        })
    }
}

/// Counts and rent range of listed units snapped to a grid cell.
#[derive(Debug, Clone, Copy)]
pub struct RentalCluster {
    /// Cell centre longitude, degrees.
    pub lon: f64,
    /// Cell centre latitude, degrees.
    pub lat: f64,
    /// Listed units in the cell.
    pub count: i64,
    /// Lowest `rent_per_day` in the cell.
    pub min_rent: Coins,
    /// Highest `rent_per_day` in the cell.
    pub max_rent: Coins,
}

row!(RentalCluster {
    lon,
    lat,
    count,
    min_rent,
    max_rent
});

/// A landlord's unit, with the tenant's display name when the tenant is a player.
#[derive(Debug, Clone)]
pub struct LandlordRental {
    /// The rental row.
    pub rental: Rental,
    /// `accounts.display_name` of the tenant. Null for an NPC or a vacancy.
    pub tenant_display_name: Option<String>,
}

impl<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> for LandlordRental {
    fn from_row(row: &'r sqlx::postgres::PgRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            rental: sqlx::FromRow::from_row(row)?,
            tenant_display_name: crate::encode::Col::col(row, "tenant_display_name")?,
        })
    }
}

const RENTAL_COLS: &str = "\
rental_id, plot_id, city_id, landlord, tenant, tenant_npc, rent_per_day, area_m2,
status, started_at, ended_at, unit_no, failed_days, created_at";

/// One rental.
///
/// Reads `game.rentals`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get(tx: &mut Tx<'_>, rental_id: RentalId) -> Result<Option<Rental>, DbError> {
    crate::encode::query_as::<Rental>(&format!(
        "select {RENTAL_COLS} from game.rentals where rental_id = $1"
    ))
    .bind(rental_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Live rentals where the account is the tenant.
///
/// Reads `game.rentals`. Does not lock. Ended rows are omitted.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn by_tenant(tx: &mut Tx<'_>, tenant: AccountId) -> Result<Vec<Rental>, DbError> {
    crate::encode::query_as::<Rental>(&format!(
        "select {RENTAL_COLS} from game.rentals
         where tenant = $1 and status <> 'ended'
         order by created_at desc"
    ))
    .bind(tenant)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Listed units in the box, optionally filtered by area and rent.
///
/// Reads `game.rentals` and `registry.buildings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("limit")` when `limit` is negative.
pub async fn listed_in_bbox(
    tx: &mut Tx<'_>,
    bbox: BBox,
    min_area_m2: Option<f32>,
    max_rent: Option<Coins>,
    limit: i64,
) -> Result<Vec<ListedRental>, DbError> {
    let limit = nonneg_limit(limit)?;
    crate::encode::query_as(&format!(
        "select {prefixed},
                ST_X(b.centroid)::float8 as lon,
                ST_Y(b.centroid)::float8 as lat
         from game.rentals as r
         join registry.buildings as b on b.plot_id = r.plot_id
         where r.status = 'listed'
           and b.centroid && ST_MakeEnvelope($1, $2, $3, $4, 4326)
           and ($5::real is null or r.area_m2 >= $5)
           and ($6::bigint is null or r.rent_per_day <= $6)
         order by r.rent_per_day, r.rental_id
         limit $7",
        prefixed = prefixed_cols()
    ))
    .bind(bbox.west)
    .bind(bbox.south)
    .bind(bbox.east)
    .bind(bbox.north)
    .bind(min_area_m2)
    .bind(max_rent)
    .bind(limit)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Listed units grouped by `ST_SnapToGrid` cells of `grid_deg` degrees,
/// optionally limited to units of at least `min_area_m2` and at most
/// `max_rent` per day.
///
/// Reads `game.rentals` and `registry.buildings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("grid")` when `grid_deg` is not positive.
pub async fn cluster_in_bbox(
    tx: &mut Tx<'_>,
    bbox: BBox,
    grid_deg: f64,
    min_area_m2: Option<f32>,
    max_rent: Option<Coins>,
) -> Result<Vec<RentalCluster>, DbError> {
    if !grid_deg.is_finite() || grid_deg <= 0.0 {
        return Err(DbError::Constraint("grid".to_owned()));
    }
    crate::encode::query_as(
        "select ST_X(ST_Centroid(snap))::float8 as lon,
                ST_Y(ST_Centroid(snap))::float8 as lat,
                count(*)::bigint as count,
                min(rent_per_day) as min_rent,
                max(rent_per_day) as max_rent
         from (
             select r.rent_per_day, ST_SnapToGrid(b.centroid, $5) as snap
             from game.rentals as r
             join registry.buildings as b on b.plot_id = r.plot_id
             where r.status = 'listed'
               and b.centroid && ST_MakeEnvelope($1, $2, $3, $4, 4326)
               and ($6::real is null or r.area_m2 >= $6)
               and ($7::bigint is null or r.rent_per_day <= $7)
         ) as snapped
         group by snap
         order by lat, lon",
    )
    .bind(bbox.west)
    .bind(bbox.south)
    .bind(bbox.east)
    .bind(bbox.north)
    .bind(grid_deg)
    .bind(min_area_m2)
    .bind(max_rent)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Inserts a unit. A frozen holding is rejected.
///
/// Writes `game.rentals`. Locks the holding row when one exists.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] on a unique live unit or a frozen plot.
pub async fn create(
    tx: &mut Tx<'_>,
    rental_id: RentalId,
    plot_id: &PlotId,
    city_id: CityId,
    landlord: Option<AccountId>,
    rent_per_day: Coins,
    area_m2: f32,
    unit_no: i16,
    status: RentalStatus,
) -> Result<Rental, DbError> {
    reject_if_frozen(tx, plot_id).await?;
    crate::encode::query_as::<Rental>(&format!(
        "insert into game.rentals
            (rental_id, plot_id, city_id, landlord, rent_per_day, area_m2, unit_no, status)
         values ($1, $2, $3, $4, $5, $6, $7, $8)
         returning {RENTAL_COLS}"
    ))
    .bind(rental_id)
    .bind(plot_id)
    .bind(city_id)
    .bind(landlord)
    .bind(rent_per_day)
    .bind(area_m2)
    .bind(unit_no)
    .bind(status)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Marks a listed unit occupied.
///
/// Writes `game.rentals`. Locks the rental row and the holding when one exists.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the rental is not listed.
pub async fn occupy(
    tx: &mut Tx<'_>,
    rental_id: RentalId,
    tenant: Option<AccountId>,
    tenant_npc: bool,
    at: DateTime<Utc>,
) -> Result<Rental, DbError> {
    let plot = plot_of(tx, rental_id).await?;
    reject_if_frozen(tx, &plot).await?;
    let row = crate::encode::query_as::<Rental>(&format!(
        "update game.rentals
         set tenant = $2, tenant_npc = $3, status = 'occupied', started_at = $4
         where rental_id = $1 and status = 'listed'
         returning {RENTAL_COLS}"
    ))
    .bind(rental_id)
    .bind(tenant)
    .bind(tenant_npc)
    .bind(at)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    row.ok_or(DbError::NotFound)
}

/// Ends a rental.
///
/// Writes `game.rentals`. Locks the rental row and the holding when one exists.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the rental is already ended or missing.
pub async fn end(
    tx: &mut Tx<'_>,
    rental_id: RentalId,
    at: DateTime<Utc>,
) -> Result<Rental, DbError> {
    let plot = plot_of(tx, rental_id).await?;
    reject_if_frozen(tx, &plot).await?;
    let row = crate::encode::query_as::<Rental>(&format!(
        "update game.rentals
         set status = 'ended', ended_at = $2
         where rental_id = $1 and status <> 'ended'
         returning {RENTAL_COLS}"
    ))
    .bind(rental_id)
    .bind(at)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    row.ok_or(DbError::NotFound)
}

/// Occupied units in a city, for the rent tick.
///
/// Reads `game.rentals`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn due_for_rent(tx: &mut Tx<'_>, city_id: CityId) -> Result<Vec<Rental>, DbError> {
    crate::encode::query_as::<Rental>(&format!(
        "select {RENTAL_COLS} from game.rentals
         where city_id = $1 and status = 'occupied'
         order by rental_id"
    ))
    .bind(city_id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Live units this account landlords.
///
/// Reads `game.rentals` and `game.accounts`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn mine_as_landlord(
    tx: &mut Tx<'_>,
    landlord: AccountId,
) -> Result<Vec<LandlordRental>, DbError> {
    crate::encode::query_as(&format!(
        "select {prefixed}, a.display_name as tenant_display_name
         from game.rentals as r
         left join game.accounts as a on a.account_id = r.tenant
         where r.landlord = $1 and r.status <> 'ended'
         order by r.plot_id, r.unit_no",
        prefixed = prefixed_cols()
    ))
    .bind(landlord)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Live units on a plot.
///
/// Reads `game.rentals`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn units_for_plot(tx: &mut Tx<'_>, plot_id: &PlotId) -> Result<Vec<Rental>, DbError> {
    crate::encode::query_as::<Rental>(&format!(
        "select {RENTAL_COLS} from game.rentals
         where plot_id = $1 and status <> 'ended'
         order by unit_no"
    ))
    .bind(plot_id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Adds one to `failed_days` and returns the new count.
///
/// Writes `game.rentals`. Locks the rental row and the holding when one exists.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the rental is missing.
pub async fn inc_failed_days(tx: &mut Tx<'_>, rental_id: RentalId) -> Result<i16, DbError> {
    let plot = plot_of(tx, rental_id).await?;
    reject_if_frozen(tx, &plot).await?;
    let days: Option<i16> = crate::encode::query_scalar(
        "update game.rentals
         set failed_days = failed_days + 1
         where rental_id = $1
         returning failed_days",
    )
    .bind(rental_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    days.ok_or(DbError::NotFound)
}

/// Sets `failed_days` back to zero.
///
/// Writes `game.rentals`. Locks the rental row and the holding when one exists.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the rental is missing.
pub async fn reset_failed_days(tx: &mut Tx<'_>, rental_id: RentalId) -> Result<(), DbError> {
    let plot = plot_of(tx, rental_id).await?;
    reject_if_frozen(tx, &plot).await?;
    let result =
        crate::encode::query("update game.rentals set failed_days = 0 where rental_id = $1")
            .bind(rental_id)
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?;
    if result.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

fn prefixed_cols() -> String {
    RENTAL_COLS
        .split(',')
        .map(str::trim)
        .filter(|col| !col.is_empty())
        .map(|col| format!("r.{col}"))
        .collect::<Vec<_>>()
        .join(", ")
}

async fn plot_of(tx: &mut Tx<'_>, rental_id: RentalId) -> Result<PlotId, DbError> {
    let plot: Option<String> = crate::encode::query_scalar(
        "select plot_id from game.rentals where rental_id = $1 for update",
    )
    .bind(rental_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    plot.map(crate::encode::parse_plot)
        .transpose()?
        .ok_or(DbError::NotFound)
}
