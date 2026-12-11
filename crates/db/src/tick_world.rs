//! The tick's view of a city: holdings, businesses, rentals, auctions,
//! mortgages, deposits and hazards, and the writes that go back.
//!
//! See [`crate::ticks`] for the rule every write here follows: a delta or a
//! compare-and-set, never a full-row overwrite from a stale copy. Each write
//! returns `false` (or the skipped count) when the row no longer matched what
//! the tick loaded; the tick skips that row.

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use sqlx::Row;
use terra_core::domain::{AccountId, AuctionId, BusinessId, CityId, MortgageId, RentalId};
use uuid::Uuid;

use crate::Tx;
use crate::error::{DbError, map_sql};

fn q(sql: &str) -> sqlx::query::Query<'_, sqlx::Postgres, sqlx::postgres::PgArguments> {
    sqlx::query(sql)
}

fn g<T>(row: &sqlx::postgres::PgRow, name: &str) -> Result<T, DbError>
where
    T: for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    row.try_get(name).map_err(map_sql)
}

/// Budget and budget effects of the city.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn city_budget(tx: &mut Tx<'_>, city: CityId) -> Result<(Value, Value), DbError> {
    let row = q("select budget, budget_effects from game.city_state where city_id = $1")
        .bind(city.get())
        .fetch_optional(tx.as_executor())
        .await
        .map_err(map_sql)?;
    match row {
        Some(row) => Ok((g(&row, "budget")?, g(&row, "budget_effects")?)),
        None => Ok((
            Value::Object(serde_json::Map::new()),
            Value::Object(serde_json::Map::new()),
        )),
    }
}

/// One holding as loaded.
#[derive(Debug, Clone)]
pub struct HoldingLoad {
    /// Plot.
    pub plot_id: String,
    /// Owner.
    pub owner: Option<AccountId>,
    /// Status text.
    pub status: String,
    /// Condition.
    pub condition: f32,
    /// Damage.
    pub damage: f32,
    /// Insured.
    pub insured: bool,
    /// Frozen by an admin.
    pub frozen: bool,
    /// Tax arrears.
    pub tax_arrears: i64,
    /// Arrears clock.
    pub arrears_since: Option<DateTime<Utc>>,
    /// Bankruptcy clock.
    pub bankrupt_since: Option<DateTime<Utc>>,
    /// Fire-sale price.
    pub fire_sale_price: Option<i64>,
    /// Acquisition price (the tax base).
    pub acquired_price: i64,
}

/// Holdings in the city, ordered by plot id.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn holdings(tx: &mut Tx<'_>, city: CityId) -> Result<Vec<HoldingLoad>, DbError> {
    let rows = q(
        "select plot_id, owner, status, condition, damage, insured, frozen,
                tax_arrears, arrears_since, bankrupt_since, fire_sale_price, acquired_price
         from game.holdings where city_id = $1 order by plot_id",
    )
    .bind(city.get())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok(HoldingLoad {
                plot_id: g(row, "plot_id")?,
                owner: g::<Option<Uuid>>(row, "owner")?.map(AccountId::from_uuid),
                status: g(row, "status")?,
                condition: g(row, "condition")?,
                damage: g(row, "damage")?,
                insured: g(row, "insured")?,
                frozen: g(row, "frozen")?,
                tax_arrears: g(row, "tax_arrears")?,
                arrears_since: g(row, "arrears_since")?,
                bankrupt_since: g(row, "bankrupt_since")?,
                fire_sale_price: g(row, "fire_sale_price")?,
                acquired_price: g(row, "acquired_price")?,
            })
        })
        .collect()
}

/// What the tick changed on one holding.
#[derive(Debug, Clone)]
pub struct HoldingChange {
    /// Plot.
    pub plot_id: String,
    /// Owner as loaded; the owner-bound group is skipped when it changed.
    pub owner_before: Option<AccountId>,
    /// Status as loaded.
    pub status_before: String,
    /// New minus old condition. Applied as a delta, clamped to 0..=1.
    pub condition_delta: f64,
    /// New minus old damage. Applied as a delta, clamped to 0..=1.
    pub damage_delta: f64,
    /// New minus old tax arrears. Applied as a delta, floored at 0.
    pub tax_arrears_delta: i64,
    /// New status, when it changed.
    pub status: Option<String>,
    /// Insured before and after, when it changed.
    pub insured: Option<(bool, bool)>,
    /// New arrears clock, when it changed.
    pub arrears_since: Option<Option<DateTime<Utc>>>,
    /// New bankruptcy clock, when it changed.
    pub bankrupt_since: Option<Option<DateTime<Utc>>>,
    /// New fire-sale price, when it changed.
    pub fire_sale_price: Option<Option<i64>>,
    /// Check owner and status even when nothing owner-bound changed. Set when
    /// a ledger charge hangs on this holding (tax, upkeep, premium): the
    /// write then tells whether the holding is still the one that was loaded.
    pub verify: bool,
}

/// Writes one [`HoldingChange`].
///
/// Condition and damage are physical, so they apply as deltas to whoever owns
/// the plot now. The rest belongs to the owner the tick loaded and is skipped
/// when the plot changed hands or status meanwhile; the return value is false
/// then.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn write_holding_change(
    tx: &mut Tx<'_>,
    change: &HoldingChange,
) -> Result<bool, DbError> {
    if change.condition_delta != 0.0 || change.damage_delta != 0.0 {
        q("update game.holdings
           set condition = least(1.0, greatest(0.0, condition + $2)),
               damage = least(1.0, greatest(0.0, damage + $3))
           where plot_id = $1")
        .bind(&change.plot_id)
        .bind(change.condition_delta)
        .bind(change.damage_delta)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    }
    let owner_bound = change.verify
        || change.tax_arrears_delta != 0
        || change.status.is_some()
        || change.insured.is_some()
        || change.arrears_since.is_some()
        || change.bankrupt_since.is_some()
        || change.fire_sale_price.is_some();
    if !owner_bound {
        return Ok(true);
    }
    let (set_insured, insured_before, insured_after) = match change.insured {
        Some((before, after)) => (true, before, after),
        None => (false, false, false),
    };
    let done = q("update game.holdings set
            tax_arrears = greatest(0, tax_arrears + $4),
            status = coalesce($5, status),
            insured = case when $6 then $8 else insured end,
            arrears_since = case when $9 then $10 else arrears_since end,
            bankrupt_since = case when $11 then $12 else bankrupt_since end,
            fire_sale_price = case when $13 then $14 else fire_sale_price end
         where plot_id = $1
           and owner is not distinct from $2
           and status = $3
           and (not $6 or insured = $7)")
    .bind(&change.plot_id)
    .bind(change.owner_before.map(AccountId::as_uuid))
    .bind(&change.status_before)
    .bind(change.tax_arrears_delta)
    .bind(&change.status)
    .bind(set_insured)
    .bind(insured_before)
    .bind(insured_after)
    .bind(change.arrears_since.is_some())
    .bind(change.arrears_since.flatten())
    .bind(change.bankrupt_since.is_some())
    .bind(change.bankrupt_since.flatten())
    .bind(change.fire_sale_price.is_some())
    .bind(change.fire_sale_price.flatten())
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(done.rows_affected() > 0)
}

/// One business as loaded for the stages.
#[derive(Debug, Clone)]
pub struct BusinessLoad {
    /// Id.
    pub business_id: BusinessId,
    /// Plot.
    pub plot_id: String,
    /// Owner.
    pub owner: AccountId,
    /// Category text.
    pub category: String,
    /// Price level text.
    pub price_level: String,
    /// Hours text.
    pub hours: String,
    /// Status text.
    pub status: String,
    /// Staff.
    pub staff: i16,
    /// Quality.
    pub quality: f32,
    /// Floor area of the holding, m2.
    pub area_m2: f64,
    /// Last hint day.
    pub last_hint_day: Option<NaiveDate>,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
}

/// Every business in the city, any status, with its plot area.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn businesses(tx: &mut Tx<'_>, city: CityId) -> Result<Vec<BusinessLoad>, DbError> {
    let rows = q(
        "select b.business_id, b.plot_id, b.owner, b.category, b.price_level, b.hours,
                b.staff, b.quality, b.status, b.last_hint_day,
                ST_X(ST_Centroid(h.geom_frozen)) as lon,
                ST_Y(ST_Centroid(h.geom_frozen)) as lat,
                ST_Area(h.geom_frozen::geography) as area_m2
         from game.businesses b
         join game.holdings h on h.plot_id = b.plot_id
         where b.city_id = $1
         order by b.business_id",
    )
    .bind(city.get())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok(BusinessLoad {
                business_id: BusinessId::from_uuid(g(row, "business_id")?),
                plot_id: g(row, "plot_id")?,
                owner: AccountId::from_uuid(g(row, "owner")?),
                category: g(row, "category")?,
                price_level: g(row, "price_level")?,
                hours: g(row, "hours")?,
                status: g(row, "status")?,
                staff: g(row, "staff")?,
                quality: g(row, "quality")?,
                area_m2: g(row, "area_m2")?,
                last_hint_day: g(row, "last_hint_day")?,
                lon: g(row, "lon")?,
                lat: g(row, "lat")?,
            })
        })
        .collect()
}

/// What the tick changed on one business.
#[derive(Debug, Clone)]
pub struct BusinessChange {
    /// Business.
    pub business_id: BusinessId,
    /// New minus old quality; a delta, clamped to 0..=1.
    pub quality_delta: f64,
    /// Status before and after, when it changed. Compare and set.
    pub status: Option<(String, String)>,
    /// New hint day, when it changed.
    pub last_hint_day: Option<Option<NaiveDate>>,
}

/// Writes one [`BusinessChange`]. False when the status compare failed.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn write_business_change(
    tx: &mut Tx<'_>,
    change: &BusinessChange,
) -> Result<bool, DbError> {
    let (set_status, before, after) = match &change.status {
        Some((before, after)) => (true, before.as_str(), after.as_str()),
        None => (false, "", ""),
    };
    let done = q("update game.businesses set
            quality = least(1.0, greatest(0.0, quality + $2)),
            status = case when $3 then $5 else status end,
            last_hint_day = case when $6 then $7 else last_hint_day end
         where business_id = $1 and (not $3 or status = $4)")
    .bind(change.business_id.as_uuid())
    .bind(change.quality_delta)
    .bind(set_status)
    .bind(before)
    .bind(after)
    .bind(change.last_hint_day.is_some())
    .bind(change.last_hint_day.flatten())
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(done.rows_affected() > 0)
}

/// Upserts one `business_hourly` row.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn upsert_business_hour(
    tx: &mut Tx<'_>,
    business: BusinessId,
    hour: DateTime<Utc>,
    customers: i32,
    revenue: i64,
    costs: i64,
) -> Result<(), DbError> {
    q(
        "insert into game.business_hourly (business_id, hour, customers, revenue, costs)
       values ($1, $2, $3, $4, $5)
       on conflict (business_id, hour) do update
       set customers = excluded.customers, revenue = excluded.revenue, costs = excluded.costs",
    )
    .bind(business.as_uuid())
    .bind(hour)
    .bind(customers)
    .bind(revenue)
    .bind(costs)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// One rental as loaded.
#[derive(Debug, Clone)]
pub struct RentalLoad {
    /// Id.
    pub rental_id: RentalId,
    /// Plot.
    pub plot_id: String,
    /// Landlord.
    pub landlord: Option<AccountId>,
    /// Tenant.
    pub tenant: Option<AccountId>,
    /// NPC tenant.
    pub tenant_npc: bool,
    /// Rent per day.
    pub rent_per_day: i64,
    /// Status text.
    pub status: String,
    /// Failed days.
    pub failed_days: i16,
    /// Start.
    pub started_at: Option<DateTime<Utc>>,
}

/// Rentals in the city, ordered by id.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn rentals(tx: &mut Tx<'_>, city: CityId) -> Result<Vec<RentalLoad>, DbError> {
    let rows = q(
        "select rental_id, plot_id, landlord, tenant, tenant_npc, rent_per_day,
                status, failed_days, started_at
         from game.rentals where city_id = $1 order by rental_id",
    )
    .bind(city.get())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok(RentalLoad {
                rental_id: RentalId::from_uuid(g(row, "rental_id")?),
                plot_id: g(row, "plot_id")?,
                landlord: g::<Option<Uuid>>(row, "landlord")?.map(AccountId::from_uuid),
                tenant: g::<Option<Uuid>>(row, "tenant")?.map(AccountId::from_uuid),
                tenant_npc: g(row, "tenant_npc")?,
                rent_per_day: g(row, "rent_per_day")?,
                status: g(row, "status")?,
                failed_days: g(row, "failed_days")?,
                started_at: g(row, "started_at")?,
            })
        })
        .collect()
}

/// What the tick changed on one rental.
#[derive(Debug, Clone)]
pub struct RentalChange {
    /// Rental.
    pub rental_id: RentalId,
    /// Status as loaded. Compare and set.
    pub status_before: String,
    /// Tenant as loaded. Compare and set.
    pub tenant_before: Option<AccountId>,
    /// New tenant.
    pub tenant: Option<AccountId>,
    /// New NPC flag.
    pub tenant_npc: bool,
    /// New status.
    pub status: String,
    /// New failed days.
    pub failed_days: i16,
    /// New start, kept when `None`.
    pub started_at: Option<DateTime<Utc>>,
    /// Game hour, stored as `ended_at` when the rental ended.
    pub hour: DateTime<Utc>,
}

/// Writes one [`RentalChange`]. False when the rental changed meanwhile (the
/// api ended it, or a tenant moved in).
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn write_rental_change(tx: &mut Tx<'_>, change: &RentalChange) -> Result<bool, DbError> {
    let ended = change.status == "ended";
    let done = q("update game.rentals set
            tenant = $4, tenant_npc = $5, status = $6, failed_days = $7,
            started_at = coalesce($8, started_at),
            ended_at = case when $9 then coalesce(ended_at, $10) else ended_at end
         where rental_id = $1 and status = $2 and tenant is not distinct from $3")
    .bind(change.rental_id.as_uuid())
    .bind(&change.status_before)
    .bind(change.tenant_before.map(AccountId::as_uuid))
    .bind(change.tenant.map(AccountId::as_uuid))
    .bind(change.tenant_npc)
    .bind(&change.status)
    .bind(change.failed_days)
    .bind(change.started_at)
    .bind(ended)
    .bind(change.hour)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(done.rows_affected() > 0)
}

/// One bid on an auction.
#[derive(Debug, Clone)]
pub struct BidLoad {
    /// Bidder.
    pub bidder: AccountId,
    /// Amount.
    pub amount: i64,
    /// Placement time.
    pub placed_at: DateTime<Utc>,
}

/// One auction as loaded, with its bids.
#[derive(Debug, Clone)]
pub struct AuctionLoad {
    /// Id.
    pub auction_id: AuctionId,
    /// Plot.
    pub plot_id: String,
    /// Kind text.
    pub kind: String,
    /// Minimum bid.
    pub min_bid: i64,
    /// End.
    pub ends_at: DateTime<Utc>,
    /// Status text.
    pub status: String,
    /// Winner.
    pub winner: Option<AccountId>,
    /// Winning amount.
    pub winning_bid: Option<i64>,
    /// Bids, ordered by time and bidder.
    pub bids: Vec<BidLoad>,
}

/// Auctions in the city with their bids.
///
/// Open fire sales that end by `closing_by` are about to be settled: their
/// holdings and then their auction rows are locked first (`for update`, in key
/// order, holding before auction like everywhere else), so
/// a plot cannot be sold, bid on or released under the settlement. Everything
/// else is read without locks.
///
/// # Errors
///
/// [`DbError::Sql`] on a read or lock failure.
pub async fn auctions(
    tx: &mut Tx<'_>,
    city: CityId,
    closing_by: DateTime<Utc>,
) -> Result<Vec<AuctionLoad>, DbError> {
    // Holding first, then the auction: the order the api, `release_plot` and
    // `fresh_start` use, so they cannot deadlock with this load.
    q("select h.plot_id from game.holdings h
       where h.plot_id in (select a.plot_id from game.auctions a
                           where a.city_id = $1 and a.status = 'open' and a.kind = 'fire_sale'
                             and a.ends_at <= $2)
       order by h.plot_id for update")
    .bind(city.get())
    .bind(closing_by)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    q("select a.auction_id from game.auctions a
       where a.city_id = $1 and a.status = 'open' and a.kind = 'fire_sale' and a.ends_at <= $2
       order by a.auction_id for update")
    .bind(city.get())
    .bind(closing_by)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let rows = q(
        "select auction_id, plot_id, kind, min_bid, ends_at, status, winner, winning_bid
         from game.auctions where city_id = $1 order by auction_id",
    )
    .bind(city.get())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        let id: Uuid = g(row, "auction_id")?;
        let bids = q("select bidder, amount, placed_at from game.bids
             where auction_id = $1 order by placed_at, bidder")
        .bind(id)
        .fetch_all(tx.as_executor())
        .await
        .map_err(map_sql)?;
        let bids = bids
            .iter()
            .map(|bid| {
                Ok(BidLoad {
                    bidder: AccountId::from_uuid(g(bid, "bidder")?),
                    amount: g(bid, "amount")?,
                    placed_at: g(bid, "placed_at")?,
                })
            })
            .collect::<Result<Vec<_>, DbError>>()?;
        out.push(AuctionLoad {
            auction_id: AuctionId::from_uuid(id),
            plot_id: g(row, "plot_id")?,
            kind: g(row, "kind")?,
            min_bid: g(row, "min_bid")?,
            ends_at: g(row, "ends_at")?,
            status: g(row, "status")?,
            winner: g::<Option<Uuid>>(row, "winner")?.map(AccountId::from_uuid),
            winning_bid: g(row, "winning_bid")?,
            bids,
        });
    }
    Ok(out)
}

/// Inserts a new fire sale. A second open auction on the plot is ignored.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn open_auction(
    tx: &mut Tx<'_>,
    auction: AuctionId,
    plot: &str,
    city: CityId,
    kind: &str,
    min_bid: i64,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
) -> Result<(), DbError> {
    q("insert into game.auctions (auction_id, plot_id, city_id, kind, min_bid, starts_at, ends_at, status)
       values ($1, $2, $3, $4, $5, $6, $7, 'open')
       on conflict do nothing")
    .bind(auction.as_uuid())
    .bind(plot)
    .bind(city.get())
    .bind(kind)
    .bind(min_bid)
    .bind(starts_at)
    .bind(ends_at)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// Marks an open auction `cancelled`. False when it was no longer open.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn cancel_auction_row(tx: &mut Tx<'_>, auction: AuctionId) -> Result<bool, DbError> {
    let done = q("update game.auctions set status = 'cancelled'
                  where auction_id = $1 and status = 'open'")
    .bind(auction.as_uuid())
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(done.rows_affected() > 0)
}

/// Locks one bid row (`for update`) and returns its amount, or `None` when the
/// bid is gone (the bidder started over, or the auction was closed). The tick
/// takes it before it posts the winner's payment, so the bid cannot vanish
/// between the payment and the transfer.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure; [`DbError::Conflict`] when the lock wait
/// times out.
pub async fn lock_bid(
    tx: &mut Tx<'_>,
    auction: AuctionId,
    bidder: AccountId,
) -> Result<Option<i64>, DbError> {
    let row = q("select amount from game.bids where auction_id = $1 and bidder = $2 for update")
        .bind(auction.as_uuid())
        .bind(bidder.as_uuid())
        .fetch_optional(tx.as_executor())
        .await
        .map_err(map_sql)?;
    row.map(|row| g(&row, "amount")).transpose()
}

/// Deletes a bid that its bidder's escrow no longer covers. The bidder keeps
/// whatever escrow is left.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn void_bid(
    tx: &mut Tx<'_>,
    auction: AuctionId,
    bidder: AccountId,
) -> Result<(), DbError> {
    q("delete from game.bids where auction_id = $1 and bidder = $2")
        .bind(auction.as_uuid())
        .bind(bidder.as_uuid())
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    Ok(())
}

/// One mortgage as loaded.
#[derive(Debug, Clone)]
pub struct MortgageLoad {
    /// Id.
    pub mortgage_id: MortgageId,
    /// Borrower.
    pub account_id: AccountId,
    /// Plot.
    pub plot_id: String,
    /// Balance.
    pub balance: i64,
    /// APR.
    pub apr: f64,
    /// Payment per day.
    pub payment_per_day: i64,
    /// Status text.
    pub status: String,
    /// Missed days.
    pub missed_days: i16,
}

/// Mortgages on plots in the city.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn mortgages(tx: &mut Tx<'_>, city: CityId) -> Result<Vec<MortgageLoad>, DbError> {
    let rows = q(
        "select m.mortgage_id, m.account_id, m.plot_id, m.balance, m.apr,
                m.payment_per_day, m.status, m.missed_days
         from game.mortgages m
         join game.holdings h on h.plot_id = m.plot_id
         where h.city_id = $1
         order by m.mortgage_id",
    )
    .bind(city.get())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok(MortgageLoad {
                mortgage_id: MortgageId::from_uuid(g(row, "mortgage_id")?),
                account_id: AccountId::from_uuid(g(row, "account_id")?),
                plot_id: g(row, "plot_id")?,
                balance: g(row, "balance")?,
                apr: g(row, "apr")?,
                payment_per_day: g(row, "payment_per_day")?,
                status: g(row, "status")?,
                missed_days: g(row, "missed_days")?,
            })
        })
        .collect()
}

/// What the tick changed on one mortgage.
#[derive(Debug, Clone)]
pub struct MortgageChange {
    /// Mortgage.
    pub mortgage_id: MortgageId,
    /// Status as loaded. Compare and set.
    pub status_before: String,
    /// New minus old balance, applied as a delta and floored at 0.
    pub balance_delta: i64,
    /// New missed days.
    pub missed_days: i16,
    /// New status.
    pub status: String,
}

/// Writes one [`MortgageChange`]. False when the status no longer matched.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn write_mortgage_change(
    tx: &mut Tx<'_>,
    change: &MortgageChange,
) -> Result<bool, DbError> {
    let done = q("update game.mortgages
         set balance = greatest(0, balance + $3), missed_days = $4, status = $5
         where mortgage_id = $1 and status = $2")
    .bind(change.mortgage_id.as_uuid())
    .bind(&change.status_before)
    .bind(change.balance_delta)
    .bind(change.missed_days)
    .bind(&change.status)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(done.rows_affected() > 0)
}

/// A deposit account.
#[derive(Debug, Clone)]
pub struct DepositLoad {
    /// Account.
    pub account_id: AccountId,
    /// Mirrored amount.
    pub amount: i64,
    /// APR.
    pub apr: f64,
}

/// Deposits of the avatars whose current city is `city`.
///
/// Interest is paid in exactly one city per account: the avatar's. Holding a
/// plot in another city does not make an account a depositor there.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn deposits_of_avatars(
    tx: &mut Tx<'_>,
    city: CityId,
) -> Result<Vec<DepositLoad>, DbError> {
    let rows = q("select d.account_id, d.amount, d.apr
         from game.deposits d
         join game.avatars a on a.account_id = d.account_id
         where a.city_id = $1
         order by d.account_id")
    .bind(city.get())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| {
            Ok(DepositLoad {
                account_id: AccountId::from_uuid(g(row, "account_id")?),
                amount: g(row, "amount")?,
                apr: g(row, "apr")?,
            })
        })
        .collect()
}

/// Sets `deposits.amount` to the ledger balance of `deposit:<account>`.
///
/// The column mirrors the ledger. Syncing from the ledger after the interest
/// is posted is idempotent, unlike adding the interest to the column.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn sync_deposit_amounts(tx: &mut Tx<'_>, accounts: &[Uuid]) -> Result<(), DbError> {
    if accounts.is_empty() {
        return Ok(());
    }
    q("update game.deposits d
       set amount = coalesce((select b.balance from game.balances b
                              where b.account = 'deposit:' || d.account_id::text), 0)
       where d.account_id = any($1)")
    .bind(accounts)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// One unprocessed hazard over the city, with what it touches.
#[derive(Debug, Clone)]
pub struct HazardLoad {
    /// Event id.
    pub event_id: String,
    /// Kind text.
    pub kind: String,
    /// Severity.
    pub severity: f32,
    /// Holdings inside the footprint, as `(plot, distance_km)`.
    pub exposures: Vec<(String, f64)>,
    /// Avatars inside the footprint.
    pub avatars: Vec<AccountId>,
}

/// Unprocessed hazards that intersect the city and were not applied here yet.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn hazards(tx: &mut Tx<'_>, city: CityId) -> Result<Vec<HazardLoad>, DbError> {
    let rows = q("select e.event_id, e.kind, e.severity, e.source
         from game.hazard_events e
         join registry.cities c on c.city_id = $1
         where e.processed_at is null
           and e.geom && c.geom
           and ST_Intersects(e.geom, c.geom)
         order by e.event_id")
    .bind(city.get())
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let mut out = Vec::new();
    for row in &rows {
        let event_id: String = g(row, "event_id")?;
        let source: Value = g(row, "source")?;
        let seen = source
            .get("processed_cities")
            .and_then(Value::as_array)
            .is_some_and(|ids| ids.iter().any(|id| id.as_i64() == Some(city.get())));
        if seen {
            continue;
        }
        let hits = q("select h.plot_id,
                    ST_Distance(ST_Centroid(h.geom_frozen)::geography,
                                ST_Centroid(e.geom)::geography) / 1000.0 as distance_km
             from game.holdings h
             join game.hazard_events e on e.event_id = $1
             where h.city_id = $2 and ST_Intersects(h.geom_frozen, e.geom)
             order by h.plot_id")
        .bind(&event_id)
        .bind(city.get())
        .fetch_all(tx.as_executor())
        .await
        .map_err(map_sql)?;
        let exposures = hits
            .iter()
            .map(|hit| Ok((g(hit, "plot_id")?, g(hit, "distance_km")?)))
            .collect::<Result<Vec<_>, DbError>>()?;
        let people = q("select a.account_id from game.avatars a
             join game.hazard_events e on e.event_id = $1
             where a.city_id = $2
               and ST_Intersects(e.geom, ST_SetSRID(ST_MakePoint(a.lon, a.lat), 4326))
             order by a.account_id")
        .bind(&event_id)
        .bind(city.get())
        .fetch_all(tx.as_executor())
        .await
        .map_err(map_sql)?;
        let avatars = people
            .iter()
            .map(|person| Ok(AccountId::from_uuid(g(person, "account_id")?)))
            .collect::<Result<Vec<_>, DbError>>()?;
        out.push(HazardLoad {
            event_id,
            kind: g(row, "kind")?,
            severity: g(row, "severity")?,
            exposures,
            avatars,
        });
    }
    Ok(out)
}

/// Records that this city applied the hazard. A repeat is a no-op.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn mark_hazard_applied(
    tx: &mut Tx<'_>,
    event_id: &str,
    city: CityId,
) -> Result<(), DbError> {
    q("update game.hazard_events
       set source = jsonb_set(
             coalesce(source, '{}'::jsonb),
             '{processed_cities}',
             coalesce(source->'processed_cities', '[]'::jsonb) || to_jsonb($2::bigint),
             true)
       where event_id = $1
         and not coalesce(source->'processed_cities', '[]'::jsonb) @> to_jsonb($2::bigint)")
    .bind(event_id)
    .bind(city.get())
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}

/// Diary facts of the local day for these accounts, ordered by account and seq.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn diary_day(
    tx: &mut Tx<'_>,
    day: NaiveDate,
    accounts: &[Uuid],
) -> Result<Vec<(AccountId, Value)>, DbError> {
    if accounts.is_empty() {
        return Ok(Vec::new());
    }
    let rows = q("select account_id, fact from game.diary_facts
                  where day = $1 and account_id = any($2)
                  order by account_id, seq")
    .bind(day)
    .bind(accounts)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)?;
    rows.iter()
        .map(|row| Ok((AccountId::from_uuid(g(row, "account_id")?), g(row, "fact")?)))
        .collect()
}

/// Replaces one account's diary for the day with `facts`.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn replace_diary_day(
    tx: &mut Tx<'_>,
    account: AccountId,
    day: NaiveDate,
    facts: &[Value],
) -> Result<(), DbError> {
    q("delete from game.diary_facts where account_id = $1 and day = $2")
        .bind(account.as_uuid())
        .bind(day)
        .execute(tx.as_executor())
        .await
        .map_err(map_sql)?;
    for (index, fact) in facts.iter().enumerate() {
        let seq = i16::try_from(index + 1).unwrap_or(i16::MAX);
        q("insert into game.diary_facts (account_id, day, seq, fact) values ($1, $2, $3, $4)")
            .bind(account.as_uuid())
            .bind(day)
            .bind(seq)
            .bind(fact)
            .execute(tx.as_executor())
            .await
            .map_err(map_sql)?;
    }
    Ok(())
}

/// Balances of the named accounts (`player:<uuid>`, `escrow:<uuid>`, ...).
/// Accounts without a row are absent from the result.
///
/// # Errors
///
/// [`DbError::Sql`] on a read failure.
pub async fn balances_of(
    tx: &mut Tx<'_>,
    accounts: &[String],
) -> Result<Vec<(String, i64)>, DbError> {
    if accounts.is_empty() {
        return Ok(Vec::new());
    }
    let rows = q("select account, balance from game.balances where account = any($1)")
        .bind(accounts)
        .fetch_all(tx.as_executor())
        .await
        .map_err(map_sql)?;
    rows.iter()
        .map(|row| Ok((g(row, "account")?, g(row, "balance")?)))
        .collect()
}

/// Writes the vacancy rate and the budget effects the stages computed.
///
/// # Errors
///
/// [`DbError::Sql`] on a write failure.
pub async fn write_city_effects(
    tx: &mut Tx<'_>,
    city: CityId,
    vacancy: f64,
    budget_effects: &Value,
) -> Result<(), DbError> {
    q(
        "update game.city_state set vacancy_rate = $2, budget_effects = $3, updated_at = now()
       where city_id = $1",
    )
    .bind(city.get())
    .bind(vacancy)
    .bind(budget_effects)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    Ok(())
}
