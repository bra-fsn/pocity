//! Owned plots. NPC plots have no row here.
//!
//! `frozen` is read with `to_jsonb` so this crate still runs before the column
//! exists. When `game.holdings.frozen` is true, write helpers return
//! [`DbError::Constraint`]`("plot_frozen")`.

use crate::encode::row;
use chrono::{DateTime, Utc};
use serde_json::Value;
use terra_core::domain::{AccountId, CityId, Coins, PlotId, PlotStatus, RentalId, RentalStatus};

use crate::Tx;
use crate::error::{DbError, map_sql};

/// One `game.holdings` row. Geometry stays in the database; see [`geom_geojson`].
#[derive(Debug, Clone)]
pub struct Holding {
    /// Column `plot_id`.
    pub plot_id: PlotId,
    /// Column `owner`. Null for a landmark.
    pub owner: Option<AccountId>,
    /// Column `status`.
    pub status: PlotStatus,
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `acquired_at`.
    pub acquired_at: DateTime<Utc>,
    /// Column `acquired_price`.
    pub acquired_price: Coins,
    /// Column `condition`, in `0..=1`.
    pub condition: f32,
    /// Column `damage`, in `0..=1`.
    pub damage: f32,
    /// Column `quality_level`.
    pub quality_level: i16,
    /// Column `floors_added`.
    pub floors_added: i16,
    /// Column `style`.
    pub style: Value,
    /// Column `insured`.
    pub insured: bool,
    /// Column `tax_arrears`.
    pub tax_arrears: Coins,
    /// Column `arrears_since`.
    pub arrears_since: Option<DateTime<Utc>>,
    /// Column `bankrupt_since`.
    pub bankrupt_since: Option<DateTime<Utc>>,
    /// Column `fire_sale_price`.
    pub fire_sale_price: Option<Coins>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
    /// Column `frozen`, or false when that column has not been migrated yet.
    pub frozen: bool,
}

row!(Holding {
    plot_id,
    owner,
    status,
    city_id,
    acquired_at,
    acquired_price,
    condition,
    damage,
    quality_level,
    floors_added,
    style,
    insured,
    tax_arrears,
    arrears_since,
    bankrupt_since,
    fire_sale_price,
    created_at,
    frozen
});

/// A live listing attached to a holding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingBrief {
    /// Column `market_listings.ask_price`.
    pub ask_price: Coins,
    /// Column `market_listings.seller`.
    pub seller: AccountId,
}

/// A non-ended rental unit on a holding, for `GET /holdings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RentalBrief {
    /// Column `rental_id`.
    pub rental_id: RentalId,
    /// Column `unit_no`.
    pub unit_no: i16,
    /// Column `status`.
    pub status: RentalStatus,
    /// Column `tenant_npc`.
    pub tenant_npc: bool,
    /// Column `rent_per_day`.
    pub rent_per_day: Coins,
}

/// One owned plot plus its listing and live rental units.
///
/// `value` in `GET /holdings` is the market value. It is not stored; callers
/// compute it from `acquired_price` and the economy. This struct carries the
/// stored fields.
#[derive(Debug, Clone)]
pub struct HoldingDetail {
    /// The holding row.
    pub holding: Holding,
    /// The player-to-player listing, when the plot is offered.
    pub listing: Option<ListingBrief>,
    /// Rental units that are not `ended`.
    pub rentals: Vec<RentalBrief>,
}

/// Optional fields for [`upgrade`]. `None` leaves the column unchanged.
#[derive(Debug, Clone, Default)]
pub struct HoldingUpgrade {
    /// New `condition`, when set.
    pub condition: Option<f32>,
    /// New `quality_level`, when set.
    pub quality_level: Option<i16>,
    /// New `floors_added`, when set.
    pub floors_added: Option<i16>,
    /// New `style`, when set.
    pub style: Option<Value>,
    /// New `damage` (absolute, not a delta), when set.
    pub damage: Option<f32>,
}

const HOLDING_COLS: &str = "\
h.plot_id, h.owner, h.status, h.city_id, h.acquired_at, h.acquired_price,
h.condition, h.damage, h.quality_level, h.floors_added, h.style, h.insured,
h.tax_arrears, h.arrears_since, h.bankrupt_since, h.fire_sale_price, h.created_at,
coalesce((to_jsonb(h) ->> 'frozen')::boolean, false) as frozen";

/// One holding.
///
/// Reads `game.holdings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get(tx: &mut Tx<'_>, plot_id: &PlotId) -> Result<Option<Holding>, DbError> {
    crate::encode::query_as::<Holding>(&format!(
        "select {HOLDING_COLS} from game.holdings as h where h.plot_id = $1"
    ))
    .bind(plot_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// One holding, locked for the rest of the transaction.
///
/// Reads `game.holdings` with `for update`. A frozen plot is still returned;
/// the caller inspects [`Holding::frozen`].
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get_for_update(tx: &mut Tx<'_>, plot_id: &PlotId) -> Result<Option<Holding>, DbError> {
    crate::encode::query_as::<Holding>(&format!(
        "select {HOLDING_COLS} from game.holdings as h where h.plot_id = $1 for update of h"
    ))
    .bind(plot_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Copies `registry.buildings` into a new owned holding.
///
/// Writes `game.holdings` (`geom_frozen` is the registry footprint). Reads
/// `registry.buildings`. Does not lock a holdings row, because the row is new.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the building is missing or has no city,
/// and [`DbError::Constraint`] when the plot is already held.
pub async fn insert_from_registry(
    tx: &mut Tx<'_>,
    plot_id: &PlotId,
    owner: AccountId,
    price: Coins,
    now: DateTime<Utc>,
) -> Result<Holding, DbError> {
    let row = crate::encode::query_as::<Holding>(&format!(
        "insert into game.holdings as h
            (plot_id, owner, status, city_id, geom_frozen, acquired_at, acquired_price)
         select b.plot_id, $2, 'owned', b.city_id, b.geom, $3, $4
         from registry.buildings as b
         where b.plot_id = $1 and b.city_id is not null
         returning {HOLDING_COLS}"
    ))
    .bind(plot_id)
    .bind(owner)
    .bind(now)
    .bind(price)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    row.ok_or(DbError::NotFound)
}

/// Holdings of one owner.
///
/// Reads `game.holdings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn by_owner(tx: &mut Tx<'_>, owner: AccountId) -> Result<Vec<Holding>, DbError> {
    crate::encode::query_as::<Holding>(&format!(
        "select {HOLDING_COLS} from game.holdings as h
         where h.owner = $1
         order by h.plot_id"
    ))
    .bind(owner)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Holdings in a city.
///
/// Reads `game.holdings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn in_city(tx: &mut Tx<'_>, city_id: CityId) -> Result<Vec<Holding>, DbError> {
    crate::encode::query_as::<Holding>(&format!(
        "select {HOLDING_COLS} from game.holdings as h
         where h.city_id = $1
         order by h.plot_id"
    ))
    .bind(city_id)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// The `GET /holdings` rows for one owner: holding, listing, and live units.
///
/// Reads `game.holdings`, `game.market_listings`, and `game.rentals`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn detail_for_owner(
    tx: &mut Tx<'_>,
    owner: AccountId,
) -> Result<Vec<HoldingDetail>, DbError> {
    let holdings = by_owner(tx, owner).await?;
    if holdings.is_empty() {
        return Ok(Vec::new());
    }
    let plots: Vec<PlotId> = holdings.iter().map(|row| row.plot_id.clone()).collect();
    let listings: Vec<ListingRow> = crate::encode::query_as(
        "select plot_id, ask_price, seller from game.market_listings where plot_id = any($1)",
    )
    .bind(&plots)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let rentals: Vec<RentalRow> = crate::encode::query_as(
        "select plot_id, rental_id, unit_no, status, tenant_npc, rent_per_day
         from game.rentals
         where plot_id = any($1) and status <> 'ended'
         order by plot_id, unit_no",
    )
    .bind(&plots)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(holdings
        .into_iter()
        .map(|holding| {
            let listing = listings
                .iter()
                .find(|row| row.plot_id == holding.plot_id)
                .map(|row| ListingBrief {
                    ask_price: row.ask_price,
                    seller: row.seller,
                });
            let unit_rows = rentals
                .iter()
                .filter(|row| row.plot_id == holding.plot_id)
                .map(|row| RentalBrief {
                    rental_id: row.rental_id,
                    unit_no: row.unit_no,
                    status: row.status,
                    tenant_npc: row.tenant_npc,
                    rent_per_day: row.rent_per_day,
                })
                .collect();
            HoldingDetail {
                holding,
                listing,
                rentals: unit_rows,
            }
        })
        .collect())
}

/// Frozen footprint as `GeoJSON`.
///
/// Reads `game.holdings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn geom_geojson(tx: &mut Tx<'_>, plot_id: &PlotId) -> Result<Option<Value>, DbError> {
    crate::encode::query_scalar(
        "select ST_AsGeoJSON(geom_frozen)::jsonb from game.holdings where plot_id = $1",
    )
    .bind(plot_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Sets `status`.
///
/// Writes `game.holdings`. Locks the row. A frozen plot is rejected.
///
/// # Errors
///
/// Returns [`DbError::NotFound`], [`DbError::Constraint`]`("plot_frozen")`, or a
/// status check failure.
pub async fn set_status(
    tx: &mut Tx<'_>,
    plot_id: &PlotId,
    status: PlotStatus,
) -> Result<Holding, DbError> {
    lock_mutable(tx, plot_id).await?;
    returning(
        tx,
        "update game.holdings as h set status = $2 where h.plot_id = $1",
        plot_id,
        |q| q.bind(status),
    )
    .await
}

/// Sets tax arrears and the timestamp they started.
///
/// Writes `game.holdings`. Locks the row. A frozen plot is rejected.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] or [`DbError::Constraint`]`("plot_frozen")`.
pub async fn set_arrears(
    tx: &mut Tx<'_>,
    plot_id: &PlotId,
    arrears: Coins,
    since: Option<DateTime<Utc>>,
) -> Result<Holding, DbError> {
    lock_mutable(tx, plot_id).await?;
    returning(
        tx,
        "update game.holdings as h
         set tax_arrears = $2, arrears_since = $3
         where h.plot_id = $1",
        plot_id,
        |q| q.bind(arrears).bind(since),
    )
    .await
}

/// Marks the plot bankrupt and stores the fire-sale price.
///
/// Writes `game.holdings`. Locks the row. A frozen plot is rejected.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] or [`DbError::Constraint`]`("plot_frozen")`.
pub async fn set_bankrupt(
    tx: &mut Tx<'_>,
    plot_id: &PlotId,
    since: DateTime<Utc>,
    fire_sale_price: Option<Coins>,
) -> Result<Holding, DbError> {
    lock_mutable(tx, plot_id).await?;
    returning(
        tx,
        "update game.holdings as h
         set status = 'bankrupt', bankrupt_since = $2, fire_sale_price = $3
         where h.plot_id = $1",
        plot_id,
        |q| q.bind(since).bind(fire_sale_price),
    )
    .await
}

/// Deletes the holding so the plot returns to the NPC pool.
///
/// Writes `game.holdings`. Locks the row. A frozen plot is rejected. A listing
/// that still points at the plot fails with a foreign-key constraint.
///
/// # Errors
///
/// Returns [`DbError::NotFound`], [`DbError::Constraint`]`("plot_frozen")`, or
/// another constraint error.
pub async fn delete(tx: &mut Tx<'_>, plot_id: &PlotId) -> Result<(), DbError> {
    lock_mutable(tx, plot_id).await?;
    let result = crate::encode::query("delete from game.holdings where plot_id = $1")
        .bind(plot_id)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    if result.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

/// Adds `delta` to `damage` and clamps the result to `0..=1`.
///
/// Writes `game.holdings`. Locks the row. A frozen plot is rejected.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] or [`DbError::Constraint`]`("plot_frozen")`.
pub async fn apply_damage(
    tx: &mut Tx<'_>,
    plot_id: &PlotId,
    delta: f32,
) -> Result<Holding, DbError> {
    lock_mutable(tx, plot_id).await?;
    returning(
        tx,
        "update game.holdings as h
         set damage = least(1::real, greatest(0::real, h.damage + $2))
         where h.plot_id = $1",
        plot_id,
        |q| q.bind(delta),
    )
    .await
}

/// Sets `insured`.
///
/// Writes `game.holdings`. Locks the row. A frozen plot is rejected.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] or [`DbError::Constraint`]`("plot_frozen")`.
pub async fn set_insured(
    tx: &mut Tx<'_>,
    plot_id: &PlotId,
    insured: bool,
) -> Result<Holding, DbError> {
    lock_mutable(tx, plot_id).await?;
    returning(
        tx,
        "update game.holdings as h set insured = $2 where h.plot_id = $1",
        plot_id,
        |q| q.bind(insured),
    )
    .await
}

/// Applies an upgrade. Unset fields stay as they are.
///
/// Writes `game.holdings`. Locks the row. A frozen plot is rejected.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] or [`DbError::Constraint`]`("plot_frozen")`.
pub async fn upgrade(
    tx: &mut Tx<'_>,
    plot_id: &PlotId,
    upgrade: &HoldingUpgrade,
) -> Result<Holding, DbError> {
    lock_mutable(tx, plot_id).await?;
    returning(
        tx,
        "update game.holdings as h
         set condition = coalesce($2, h.condition),
             quality_level = coalesce($3, h.quality_level),
             floors_added = coalesce($4, h.floors_added),
             style = coalesce($5, h.style),
             damage = coalesce($6, h.damage)
         where h.plot_id = $1",
        plot_id,
        |q| {
            q.bind(upgrade.condition)
                .bind(upgrade.quality_level)
                .bind(upgrade.floors_added)
                .bind(upgrade.style.clone())
                .bind(upgrade.damage)
        },
    )
    .await
}

/// Locks the holding and rejects a frozen plot.
///
/// Missing rows are [`DbError::NotFound`].
pub(crate) async fn lock_mutable(tx: &mut Tx<'_>, plot_id: &PlotId) -> Result<(), DbError> {
    let frozen: Option<bool> = crate::encode::query_scalar(
        "select coalesce((to_jsonb(h) ->> 'frozen')::boolean, false)
         from game.holdings as h
         where h.plot_id = $1
         for update",
    )
    .bind(plot_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    match frozen {
        None => Err(DbError::NotFound),
        Some(true) => Err(DbError::Constraint("plot_frozen".to_owned())),
        Some(false) => Ok(()),
    }
}

/// Locks a holding when one exists and rejects it when frozen.
///
/// A plot with no holding is left alone, so NPC auctions and listings of
/// buildings that are not owned yet can proceed.
pub(crate) async fn reject_if_frozen(tx: &mut Tx<'_>, plot_id: &PlotId) -> Result<(), DbError> {
    let frozen: Option<bool> = crate::encode::query_scalar(
        "select coalesce((to_jsonb(h) ->> 'frozen')::boolean, false)
         from game.holdings as h
         where h.plot_id = $1
         for update",
    )
    .bind(plot_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    if frozen == Some(true) {
        Err(DbError::Constraint("plot_frozen".to_owned()))
    } else {
        Ok(())
    }
}

async fn returning(
    tx: &mut Tx<'_>,
    sql: &str,
    plot_id: &PlotId,
    bind: impl FnOnce(crate::encode::Rows<'_, Holding>) -> crate::encode::Rows<'_, Holding>,
) -> Result<Holding, DbError> {
    let sql = format!("{sql} returning {HOLDING_COLS}");
    let query = bind(crate::encode::query_as::<Holding>(&sql).bind(plot_id));
    query
        .fetch_optional(tx.as_executor())
        .await
        .map_err(map_sql)?
        .ok_or(DbError::NotFound)
}

struct ListingRow {
    plot_id: PlotId,
    ask_price: Coins,
    seller: AccountId,
}

row!(ListingRow {
    plot_id,
    ask_price,
    seller
});

struct RentalRow {
    plot_id: PlotId,
    rental_id: RentalId,
    unit_no: i16,
    status: RentalStatus,
    tenant_npc: bool,
    rent_per_day: Coins,
}

row!(RentalRow {
    plot_id,
    rental_id,
    unit_no,
    status,
    tenant_npc,
    rent_per_day
});
