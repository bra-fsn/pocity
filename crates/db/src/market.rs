//! Player listings, auctions, and NPC buildings a player can buy.

use crate::Tx;
use crate::encode::row;
use crate::error::{DbError, map_sql, nonneg_limit};
use crate::geo::BBox;
use crate::holdings::reject_if_frozen;
use crate::registry::{BUILDING_COLS, Building};
use chrono::{DateTime, Utc};
use terra_core::domain::{AccountId, AuctionId, AuctionKind, AuctionStatus, CityId, Coins, PlotId};

/// One `game.market_listings` row.
#[derive(Debug, Clone)]
pub struct MarketListing {
    /// Column `plot_id`.
    pub plot_id: PlotId,
    /// Column `seller`.
    pub seller: AccountId,
    /// Column `ask_price`.
    pub ask_price: Coins,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(MarketListing {
    plot_id,
    seller,
    ask_price,
    created_at
});

/// One `game.auctions` row.
#[derive(Debug, Clone)]
pub struct Auction {
    /// Column `auction_id`.
    pub auction_id: AuctionId,
    /// Column `plot_id`.
    pub plot_id: PlotId,
    /// Column `city_id`.
    pub city_id: CityId,
    /// Column `kind`.
    pub kind: AuctionKind,
    /// Column `min_bid`.
    pub min_bid: Coins,
    /// Column `starts_at`.
    pub starts_at: DateTime<Utc>,
    /// Column `ends_at`.
    pub ends_at: DateTime<Utc>,
    /// Column `status`.
    pub status: AuctionStatus,
    /// Column `winner`.
    pub winner: Option<AccountId>,
    /// Column `winning_bid`.
    pub winning_bid: Option<Coins>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(Auction {
    auction_id,
    plot_id,
    city_id,
    kind,
    min_bid,
    starts_at,
    ends_at,
    status,
    winner,
    winning_bid,
    created_at
});

/// One `game.bids` row.
#[derive(Debug, Clone)]
pub struct Bid {
    /// Column `auction_id`.
    pub auction_id: AuctionId,
    /// Column `bidder`.
    pub bidder: AccountId,
    /// Column `amount`.
    pub amount: Coins,
    /// Column `placed_at`.
    pub placed_at: DateTime<Utc>,
    /// Column `created_at`.
    pub created_at: DateTime<Utc>,
}

row!(Bid {
    auction_id,
    bidder,
    amount,
    placed_at,
    created_at
});

/// An open auction whose building centroid is inside a box.
#[derive(Debug, Clone)]
pub struct OpenAuction {
    /// The auction.
    pub auction: Auction,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
    /// Highest bid, when anyone has bid.
    pub top_bid: Option<Coins>,
}

impl<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> for OpenAuction {
    fn from_row(row: &'r sqlx::postgres::PgRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            auction: sqlx::FromRow::from_row(row)?,
            lon: crate::encode::Col::col(row, "lon")?,
            lat: crate::encode::Col::col(row, "lat")?,
            top_bid: crate::encode::Col::col(row, "top_bid")?,
        })
    }
}

/// Inserts a listing. The holding must exist and must not be frozen.
///
/// Writes `game.market_listings`. Locks the holding row.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("plot_frozen")` or a foreign-key error.
pub async fn create_listing(
    tx: &mut Tx<'_>,
    plot_id: &PlotId,
    seller: AccountId,
    ask_price: Coins,
) -> Result<MarketListing, DbError> {
    reject_if_frozen(tx, plot_id).await?;
    crate::encode::query_as(
        "insert into game.market_listings (plot_id, seller, ask_price)
         values ($1, $2, $3)
         returning plot_id, seller, ask_price, created_at",
    )
    .bind(plot_id)
    .bind(seller)
    .bind(ask_price)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// One listing.
///
/// Reads `game.market_listings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn listing(tx: &mut Tx<'_>, plot_id: &PlotId) -> Result<Option<MarketListing>, DbError> {
    crate::encode::query_as(
        "select plot_id, seller, ask_price, created_at
         from game.market_listings where plot_id = $1",
    )
    .bind(plot_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Changes the ask. The holding must not be frozen.
///
/// Writes `game.market_listings`. Locks the holding row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no listing.
pub async fn update_listing(
    tx: &mut Tx<'_>,
    plot_id: &PlotId,
    ask_price: Coins,
) -> Result<MarketListing, DbError> {
    reject_if_frozen(tx, plot_id).await?;
    let row: Option<MarketListing> = crate::encode::query_as(
        "update game.market_listings set ask_price = $2 where plot_id = $1
         returning plot_id, seller, ask_price, created_at",
    )
    .bind(plot_id)
    .bind(ask_price)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    row.ok_or(DbError::NotFound)
}

/// Removes a listing. The holding must not be frozen.
///
/// Writes `game.market_listings`. Locks the holding row.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when there is no listing.
pub async fn delete_listing(tx: &mut Tx<'_>, plot_id: &PlotId) -> Result<(), DbError> {
    reject_if_frozen(tx, plot_id).await?;
    let result = crate::encode::query("delete from game.market_listings where plot_id = $1")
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

/// Opens an auction. A frozen holding is rejected; a plot with no holding is allowed.
///
/// Writes `game.auctions`. Locks the holding row when one exists.
///
/// # Errors
///
/// Returns [`DbError::Constraint`] when the plot already has an open auction.
pub async fn open_auction(
    tx: &mut Tx<'_>,
    auction_id: AuctionId,
    plot_id: &PlotId,
    city_id: CityId,
    kind: AuctionKind,
    min_bid: Coins,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
) -> Result<Auction, DbError> {
    reject_if_frozen(tx, plot_id).await?;
    crate::encode::query_as(
        "insert into game.auctions
            (auction_id, plot_id, city_id, kind, min_bid, starts_at, ends_at, status)
         values ($1, $2, $3, $4, $5, $6, $7, 'open')
         returning auction_id, plot_id, city_id, kind, min_bid, starts_at, ends_at,
                   status, winner, winning_bid, created_at",
    )
    .bind(auction_id)
    .bind(plot_id)
    .bind(city_id)
    .bind(kind)
    .bind(min_bid)
    .bind(starts_at)
    .bind(ends_at)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// One auction.
///
/// Reads `game.auctions`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get(tx: &mut Tx<'_>, auction_id: AuctionId) -> Result<Option<Auction>, DbError> {
    crate::encode::query_as(
        "select auction_id, plot_id, city_id, kind, min_bid, starts_at, ends_at,
                status, winner, winning_bid, created_at
         from game.auctions where auction_id = $1",
    )
    .bind(auction_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// One auction, locked `for update`: the lock the tick takes to settle, so a
/// bid on it waits for this transaction.
///
/// Reads `game.auctions`. Locks the plot's holding, then the auction row: the
/// order every other writer uses (`release_plot`, `fresh_start`, the tick), so
/// none of them can deadlock with a bid.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn get_for_update(
    tx: &mut Tx<'_>,
    auction_id: AuctionId,
) -> Result<Option<Auction>, DbError> {
    crate::encode::query(
        "select plot_id from game.holdings
         where plot_id = (select plot_id from game.auctions where auction_id = $1)
         for update",
    )
    .bind(auction_id)
    .execute(tx.as_executor())
    .await
    .map_err(map_sql)?;
    crate::encode::query_as(
        "select auction_id, plot_id, city_id, kind, min_bid, starts_at, ends_at,
                status, winner, winning_bid, created_at
         from game.auctions where auction_id = $1 for update",
    )
    .bind(auction_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// The open auction on a plot, with its building centroid and top bid.
///
/// Reads `game.auctions`, `game.bids` and `registry.buildings`. Does not lock.
/// A plot has at most one open auction.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn open_for_plot(
    tx: &mut Tx<'_>,
    plot_id: &PlotId,
) -> Result<Option<OpenAuction>, DbError> {
    crate::encode::query_as(
        "select a.auction_id, a.plot_id, a.city_id, a.kind, a.min_bid, a.starts_at, a.ends_at,
                a.status, a.winner, a.winning_bid, a.created_at,
                ST_X(b.centroid)::float8 as lon,
                ST_Y(b.centroid)::float8 as lat,
                (select max(amount) from game.bids where auction_id = a.auction_id) as top_bid
         from game.auctions as a
         join registry.buildings as b on b.plot_id = a.plot_id
         where a.plot_id = $1 and a.status = 'open'
         limit 1",
    )
    .bind(plot_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Open auctions whose building centroid is inside `bbox`.
///
/// Reads `game.auctions`, `game.bids`, and `registry.buildings`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("limit")` when `limit` is negative.
pub async fn open_in_bbox(
    tx: &mut Tx<'_>,
    bbox: BBox,
    limit: i64,
) -> Result<Vec<OpenAuction>, DbError> {
    let limit = nonneg_limit(limit)?;
    crate::encode::query_as(
        "select a.auction_id, a.plot_id, a.city_id, a.kind, a.min_bid, a.starts_at, a.ends_at,
                a.status, a.winner, a.winning_bid, a.created_at,
                ST_X(b.centroid)::float8 as lon,
                ST_Y(b.centroid)::float8 as lat,
                (select max(amount) from game.bids where auction_id = a.auction_id) as top_bid
         from game.auctions as a
         join registry.buildings as b on b.plot_id = a.plot_id
         where a.status = 'open'
           and b.centroid && ST_MakeEnvelope($1, $2, $3, $4, 4326)
         order by a.ends_at
         limit $5",
    )
    .bind(bbox.west)
    .bind(bbox.south)
    .bind(bbox.east)
    .bind(bbox.north)
    .bind(limit)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Open auctions that end at or before `at`.
///
/// Reads `game.auctions`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Sql`] on a read failure.
pub async fn ending_before(tx: &mut Tx<'_>, at: DateTime<Utc>) -> Result<Vec<Auction>, DbError> {
    crate::encode::query_as(
        "select auction_id, plot_id, city_id, kind, min_bid, starts_at, ends_at,
                status, winner, winning_bid, created_at
         from game.auctions
         where status = 'open' and ends_at <= $1
         order by ends_at, auction_id",
    )
    .bind(at)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Marks an auction settled.
///
/// Writes `game.auctions`. Locks the auction row and the holding when one exists.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the auction is not open.
pub async fn settle(
    tx: &mut Tx<'_>,
    auction_id: AuctionId,
    winner: Option<AccountId>,
    winning_bid: Option<Coins>,
) -> Result<Auction, DbError> {
    let plot: Option<String> = crate::encode::query_scalar(
        "select plot_id from game.auctions where auction_id = $1 and status = 'open' for update",
    )
    .bind(auction_id)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let Some(plot_id) = plot.map(crate::encode::parse_plot).transpose()? else {
        return Err(DbError::NotFound);
    };
    reject_if_frozen(tx, &plot_id).await?;
    let row: Option<Auction> = crate::encode::query_as(
        "update game.auctions
         set status = 'settled', winner = $2, winning_bid = $3
         where auction_id = $1 and status = 'open'
         returning auction_id, plot_id, city_id, kind, min_bid, starts_at, ends_at,
                   status, winner, winning_bid, created_at",
    )
    .bind(auction_id)
    .bind(winner)
    .bind(winning_bid)
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    row.ok_or(DbError::NotFound)
}

/// Inserts a bid or replaces the bidder's amount.
///
/// Locks the auction row first (the same lock [`settle`] takes), then checks
/// that it is still `open` and that `placed_at` is before `ends_at`, so a bid
/// racing a settlement cannot land in a settled auction. Writes `game.bids`.
/// Does not move coins; the caller posts `bid_escrow` through the ledger in
/// the same transaction.
///
/// # Errors
///
/// Returns [`DbError::NotFound`] when the auction is missing,
/// [`DbError::Constraint`]`("auction_closed")` when it is settled, cancelled or
/// past its end, and [`DbError::Constraint`] when the bidder account does not
/// exist.
pub async fn upsert_bid(
    tx: &mut Tx<'_>,
    auction_id: AuctionId,
    bidder: AccountId,
    amount: Coins,
    placed_at: DateTime<Utc>,
) -> Result<Bid, DbError> {
    let state: Option<(String, DateTime<Utc>)> = sqlx::query_as(
        "select status, ends_at from game.auctions where auction_id = $1 for update",
    )
    .bind(auction_id.as_uuid())
    .fetch_optional(tx.as_executor())
    .await
    .map_err(map_sql)?;
    let Some((status, ends_at)) = state else {
        return Err(DbError::NotFound);
    };
    if status != "open" || ends_at <= placed_at {
        return Err(DbError::Constraint("auction_closed".to_owned()));
    }
    crate::encode::query_as(
        "insert into game.bids (auction_id, bidder, amount, placed_at)
         values ($1, $2, $3, $4)
         on conflict (auction_id, bidder) do update
           set amount = excluded.amount, placed_at = excluded.placed_at
         returning auction_id, bidder, amount, placed_at, created_at",
    )
    .bind(auction_id)
    .bind(bidder)
    .bind(amount)
    .bind(placed_at)
    .fetch_one(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// Bids on an auction, highest amount first.
///
/// Reads `game.bids`. Does not lock.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("limit")` when `limit` is negative.
pub async fn top_bids(
    tx: &mut Tx<'_>,
    auction_id: AuctionId,
    limit: i64,
) -> Result<Vec<Bid>, DbError> {
    let limit = nonneg_limit(limit)?;
    crate::encode::query_as(
        "select auction_id, bidder, amount, placed_at, created_at
         from game.bids
         where auction_id = $1
         order by amount desc, placed_at asc
         limit $2",
    )
    .bind(auction_id)
    .bind(limit)
    .fetch_all(tx.as_executor())
    .await
    .map_err(map_sql)
}

/// NPC buildings in the box: no holdings row, and not civic.
///
/// Reads `registry.buildings` and `game.holdings`. Does not lock. With
/// `residential_only` only `residential` and `mixed` buildings are returned;
/// otherwise every building that is neither `civic` nor tagged with a civic
/// kind. Results are ordered by area, smallest first.
///
/// # Errors
///
/// Returns [`DbError::Constraint`]`("limit")` when `limit` is negative.
pub async fn buyable_in_bbox(
    tx: &mut Tx<'_>,
    bbox: BBox,
    residential_only: bool,
    limit: i64,
) -> Result<Vec<Building>, DbError> {
    let limit = nonneg_limit(limit)?;
    let kind_sql = if residential_only {
        "kind in ('residential', 'mixed')"
    } else {
        "kind <> 'civic' and civic_kind is null"
    };
    crate::encode::query_as::<Building>(&format!(
        "select {BUILDING_COLS}
         from registry.buildings as b
         where {kind_sql}
           and centroid && ST_MakeEnvelope($1, $2, $3, $4, 4326)
           and not exists (
               select 1 from game.holdings as h where h.plot_id = b.plot_id
           )
         order by area_m2 asc, plot_id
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
