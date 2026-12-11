//! Player businesses and their hourly books.

use crate::encode::row;
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use terra_core::domain::{
    AccountId, BusinessCategory, BusinessId, BusinessStatus, CityId, Coins, OpeningHours, PlotId,
    PoiId, PriceLevel,
};

use crate::Tx;
use crate::error::{DbError, map_sql};
use crate::holdings::reject_if_frozen;

/// One `game.businesses` row.
#[derive(Debug, Clone)]
pub struct Business {
    /// Column `business_id`.
    pub business_id: BusinessId,
    /// Column `plot_id`.
    pub plot_id: PlotId,
    /// Column `owner`.
    pub owner: AccountId,
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `category`.
    pub category: BusinessCategory,
    /// Column `name_parts`.
    pub name_parts: Value,
    /// Column `price_level`.
    pub price_level: PriceLevel,
    /// Column `hours`.
    pub hours: OpeningHours,
    /// Column `staff`.
    pub staff: i16,
    /// Column `quality`.
    pub quality: f32,
    /// Column `status`.
    pub status: BusinessStatus,
    /// Column `origin_poi_id`.
    pub origin_poi_id: Option<PoiId>,
    /// Column `opened_at`.
    pub opened_at: DateTime<Utc>,
    /// Column `last_hint_day`.
    pub last_hint_day: Option<NaiveDate>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(Business {
    business_id,
    plot_id,
    owner,
    city_id,
    category,
    name_parts,
    price_level,
    hours,
    staff,
    quality,
    status,
    origin_poi_id,
    opened_at,
    last_hint_day,
    created_at
});

/// One `game.business_hourly` row.
#[derive(Debug, Clone, Copy)]
pub struct BusinessHour {
    /// Column `business_id`.
    pub business_id: BusinessId,
    /// Column `hour`.
    pub hour: DateTime<Utc>,
    /// Column `customers`.
    pub customers: i32,
    /// Column `revenue`.
    pub revenue: Coins,
    /// Column `costs`.
    pub costs: Coins,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(BusinessHour {
    business_id,
    hour,
    customers,
    revenue,
    costs,
    created_at
});

/// Settings written by [`update_settings`].
#[derive(Debug, Clone)]
pub struct BusinessSettings {
    /// Column `price_level`.
    pub price_level: PriceLevel,
    /// Column `hours`.
    pub hours: OpeningHours,
    /// Column `staff`.
    pub staff: i16,
    /// Column `quality`.
    pub quality: f32,
    /// Column `name_parts`.
    pub name_parts: Value,
    /// Column `last_hint_day`. `None` keeps the stored value.
    pub last_hint_day: Option<NaiveDate>,
}

const BUSINESS_COLS: &str = "\
business_id, plot_id, owner, city_id, category, name_parts, price_level, hours,
staff, quality, status, origin_poi_id, opened_at, last_hint_day, created_at";

/// One business.
///
/// Reads `game.businesses`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get(tx: &mut Tx<'_>, id: BusinessId) -> Result<Option<Business>, DbError> {
    crate::encode::query_as::<Business>(&format!(
        "select {BUSINESS_COLS} from game.businesses where business_id = $1"
    ))
    .bind(id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Inserts a business. A frozen holding is rejected.
///
/// Writes `game.businesses`. Locks the holding row when one exists.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] on a frozen plot or a bad category.
pub async fn create(
    tx: &mut Tx<'_>,
    business_id: BusinessId,
    plot_id: &PlotId,
    owner: AccountId,
    city_id: CityId,
    category: BusinessCategory,
    name_parts: &Value,
    origin_poi_id: Option<&PoiId>,
) -> Result<Business, DbError> {
    reject_if_frozen(tx, plot_id).await?;
    crate::encode::query_as::<Business>(&format!(
        "insert into game.businesses
            (business_id, plot_id, owner, city_id, category, name_parts, origin_poi_id)
         values ($1, $2, $3, $4, $5, $6, $7)
         returning {BUSINESS_COLS}"
    ))
    .bind(business_id)
    .bind(plot_id)
    .bind(owner)
    .bind(city_id)
    .bind(category)
    .bind(name_parts)
    .bind(origin_poi_id)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Replaces price, hours, staff, quality, name, and the hint day.
///
/// Writes `game.businesses`. Locks the business row and the holding.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the business is missing.
pub async fn update_settings(
    tx: &mut Tx<'_>,
    id: BusinessId,
    settings: &BusinessSettings,
) -> Result<Business, DbError> {
    let plot = plot_of(tx, id).await?;
    reject_if_frozen(tx, &plot).await?;
    let row = crate::encode::query_as::<Business>(&format!(
        "update game.businesses
         set price_level = $2, hours = $3, staff = $4, quality = $5,
             name_parts = $6, last_hint_day = coalesce($7, last_hint_day)
         where business_id = $1
         returning {BUSINESS_COLS}"
    ))
    .bind(id)
    .bind(settings.price_level)
    .bind(settings.hours)
    .bind(settings.staff)
    .bind(settings.quality)
    .bind(&settings.name_parts)
    .bind(settings.last_hint_day)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    row.ok_or(DbError::NotFound)
}

/// Sets `status` to `closed`.
///
/// Writes `game.businesses`. Locks the business row and the holding.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the business is missing.
pub async fn close(tx: &mut Tx<'_>, id: BusinessId) -> Result<Business, DbError> {
    let plot = plot_of(tx, id).await?;
    reject_if_frozen(tx, &plot).await?;
    let row = crate::encode::query_as::<Business>(&format!(
        "update game.businesses set status = 'closed' where business_id = $1
         returning {BUSINESS_COLS}"
    ))
    .bind(id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    row.ok_or(DbError::NotFound)
}

/// Businesses in a city, optionally one category. Open and closed are both returned.
///
/// Reads `game.businesses`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn in_city_by_category(
    tx: &mut Tx<'_>,
    city_id: CityId,
    category: Option<BusinessCategory>,
) -> Result<Vec<Business>, DbError> {
    crate::encode::query_as::<Business>(&format!(
        "select {BUSINESS_COLS} from game.businesses
         where city_id = $1 and ($2::text is null or category = $2)
         order by category, business_id"
    ))
    .bind(city_id)
    .bind(category.map(BusinessCategory::as_str))
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Open businesses on a plot, ordered by id.
///
/// Reads `game.businesses`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn open_on_plot(tx: &mut Tx<'_>, plot_id: &PlotId) -> Result<Vec<Business>, DbError> {
    crate::encode::query_as::<Business>(&format!(
        "select {BUSINESS_COLS} from game.businesses
         where plot_id = $1 and status = 'open'
         order by business_id"
    ))
    .bind(plot_id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Open businesses an account owns, ordered by id.
///
/// Reads `game.businesses`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn open_of_owner(tx: &mut Tx<'_>, owner: AccountId) -> Result<Vec<Business>, DbError> {
    crate::encode::query_as::<Business>(&format!(
        "select {BUSINESS_COLS} from game.businesses
         where owner = $1 and status = 'open'
         order by business_id"
    ))
    .bind(owner)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Inserts or replaces one hourly sample.
///
/// Writes `game.business_hourly`. Locks the conflicting hourly row on update.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when the business does not exist.
pub async fn record_hour(
    tx: &mut Tx<'_>,
    business_id: BusinessId,
    hour: DateTime<Utc>,
    customers: i32,
    revenue: Coins,
    costs: Coins,
) -> Result<BusinessHour, DbError> {
    crate::encode::query_as(
        "insert into game.business_hourly (business_id, hour, customers, revenue, costs)
         values ($1, $2, $3, $4, $5)
         on conflict (business_id, hour) do update
           set customers = excluded.customers,
               revenue = excluded.revenue,
               costs = excluded.costs
         returning business_id, hour, customers, revenue, costs, created_at",
    )
    .bind(business_id)
    .bind(hour)
    .bind(customers)
    .bind(revenue)
    .bind(costs)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Hourly samples from the thirty days before `now`.
///
/// Reads `game.business_hourly`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn series_30d(
    tx: &mut Tx<'_>,
    id: BusinessId,
    now: DateTime<Utc>,
) -> Result<Vec<BusinessHour>, DbError> {
    crate::encode::query_as(
        "select business_id, hour, customers, revenue, costs, created_at
         from game.business_hourly
         where business_id = $1 and hour >= $2 - interval '30 days'
         order by hour",
    )
    .bind(id)
    .bind(now)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Avatars whose familiarity with this business is regular or favourite.
///
/// Reads `game.place_familiarity`. Level 2 is `regular`. Does not lock.
/// The place id is the business id's text form.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn regulars_count(tx: &mut Tx<'_>, id: BusinessId) -> Result<i64, DbError> {
    crate::encode::query_scalar(
        "select count(*)::bigint from game.place_familiarity
         where place_id = $1 and level >= 2",
    )
    .bind(id.to_string())
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

async fn plot_of(tx: &mut Tx<'_>, id: BusinessId) -> Result<PlotId, DbError> {
    let plot: Option<String> = crate::encode::query_scalar(
        "select plot_id from game.businesses where business_id = $1 for update",
    )
    .bind(id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    plot.map(crate::encode::parse_plot)
        .transpose()?
        .ok_or(DbError::NotFound)
}
