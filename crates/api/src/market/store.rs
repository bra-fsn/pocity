//! Persistence seam.
//!
//! `live` implements this with `terra-db`. Tests implement it in memory.
//! Every method runs inside the caller's transaction.

use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use terra_core::domain::{
    AccountId, AuctionId, CityId, Coins, Housing, LedgerAccount, LedgerKind, MortgageId, PlotId,
    RentalId,
};
use terra_core::reality::RealitySnapshot;

use super::model::{
    Auction, AvatarSnap, BBox, Bid, CitySnap, ClusterBody, Holding, Listing, Mortgage, PlotSnap,
    Rental,
};
use crate::error::ApiError;

/// Database operations the market handlers need.
///
/// Write methods lock the rows they change. `posted` is true only after a
/// committed ledger transaction used this idempotency key.
#[async_trait::async_trait]
pub trait MarketStore: Send {
    /// Registry building, with centroid longitude and latitude.
    async fn plot(&mut self, plot_id: &PlotId) -> Result<Option<PlotSnap>, ApiError>;

    /// Holding locked for update. Missing means the plot is still NPC-owned.
    async fn holding(&mut self, plot_id: &PlotId) -> Result<Option<Holding>, ApiError>;

    /// City registry plus `city_state`, creating the state row when needed.
    async fn city(&mut self, city_id: CityId) -> Result<CitySnap, ApiError>;

    /// Latest reality snapshot for an ISO country code.
    async fn reality(&mut self, country: &str) -> Result<RealitySnapshot, ApiError>;

    /// Avatar row.
    async fn avatar(&mut self, account: AccountId) -> Result<Option<AvatarSnap>, ApiError>;

    /// Set housing and home. `at` updates longitude and latitude when set.
    async fn set_home(
        &mut self,
        account: AccountId,
        housing: Housing,
        home: Option<PlotId>,
        at: Option<(f64, f64)>,
    ) -> Result<(), ApiError>;

    /// Workplace coordinates.
    async fn poi_lonlat(&mut self, poi_id: &str) -> Result<Option<(f64, f64)>, ApiError>;

    /// True when a committed ledger transaction already used `idem`.
    async fn posted(&mut self, idem: Uuid) -> Result<bool, ApiError>;

    /// Current balance of one ledger account.
    async fn balance(&mut self, account: LedgerAccount) -> Result<Coins, ApiError>;

    /// Post one balanced transaction. `Ok(false)` means `idem` was already
    /// posted: nothing moved, and the caller must stop and report a replay.
    async fn post(
        &mut self,
        kind: LedgerKind,
        idem: Uuid,
        city: Option<CityId>,
        plot: Option<&PlotId>,
        meta: Value,
        lines: &[(LedgerAccount, Coins)],
    ) -> Result<bool, ApiError>;

    /// Insert a holding copied from the registry.
    async fn insert_holding(
        &mut self,
        plot: &PlotSnap,
        owner: AccountId,
        price: Coins,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError>;

    /// Toggle insurance.
    async fn set_insured(&mut self, plot_id: &PlotId, on: bool) -> Result<(), ApiError>;

    /// Give a plot back to the NPC pool: cancels its auction (refunding bids),
    /// deletes the listing, ends the rentals, clears homes, closes businesses
    /// and deletes the holding. Returns the player tenants that were in it.
    async fn release_plot(
        &mut self,
        plot_id: &PlotId,
        now: DateTime<Utc>,
    ) -> Result<Vec<AccountId>, ApiError>;

    /// Hand a plot from `seller` to `buyer` after the money moved: cancels
    /// the auction, deletes the listing, points the live rentals at the buyer,
    /// clears the seller's home and sets the owner and the price paid.
    async fn transfer_plot(
        &mut self,
        plot_id: &PlotId,
        seller: AccountId,
        buyer: AccountId,
        price: Coins,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError>;

    /// Set condition, typically to 1 after an upgrade.
    async fn set_condition(&mut self, plot_id: &PlotId, condition: f64) -> Result<(), ApiError>;

    /// Increment `floors_added` by one.
    async fn add_floor(&mut self, plot_id: &PlotId) -> Result<(), ApiError>;

    /// Replace the style preset payload.
    async fn set_style(&mut self, plot_id: &PlotId, style: Value) -> Result<(), ApiError>;

    /// Replace hazard damage. Zero clears it.
    async fn set_damage(&mut self, plot_id: &PlotId, damage: f64) -> Result<(), ApiError>;

    /// P2P ask.
    async fn listing(&mut self, plot_id: &PlotId) -> Result<Option<Listing>, ApiError>;

    /// Create a P2P ask.
    async fn insert_listing(
        &mut self,
        plot_id: &PlotId,
        seller: AccountId,
        ask: Coins,
    ) -> Result<(), ApiError>;

    /// Withdraw a P2P ask.
    async fn delete_listing(&mut self, plot_id: &PlotId) -> Result<(), ApiError>;

    /// Auction by id.
    async fn auction(&mut self, id: AuctionId) -> Result<Option<Auction>, ApiError>;

    /// Open auction on a plot, if any.
    async fn open_auction(&mut self, plot_id: &PlotId) -> Result<Option<Auction>, ApiError>;

    /// Open auctions whose centroid lies in the bbox, with coordinates.
    async fn auctions_in_bbox(&mut self, bbox: BBox) -> Result<Vec<Auction>, ApiError>;

    /// Current bids, highest first.
    async fn bids(&mut self, auction: AuctionId) -> Result<Vec<Bid>, ApiError>;

    /// Insert or replace one bidder's amount.
    async fn upsert_bid(
        &mut self,
        auction: AuctionId,
        bidder: AccountId,
        amount: Coins,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError>;

    /// Units on a building, including ended rows.
    async fn rentals_for_plot(&mut self, plot_id: &PlotId) -> Result<Vec<Rental>, ApiError>;

    /// One unit.
    async fn rental(&mut self, id: RentalId) -> Result<Option<Rental>, ApiError>;

    /// The caller's current occupied unit.
    async fn rental_for_tenant(&mut self, account: AccountId) -> Result<Option<Rental>, ApiError>;

    /// Insert a unit row. The id is already assigned.
    async fn insert_rental(&mut self, rental: Rental) -> Result<(), ApiError>;

    /// Mark a listed unit occupied by a player.
    async fn occupy_rental(
        &mut self,
        id: RentalId,
        tenant: AccountId,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError>;

    /// End a unit.
    async fn end_rental(&mut self, id: RentalId, now: DateTime<Utc>) -> Result<(), ApiError>;

    /// Delete a vacant listing.
    async fn delete_rental(&mut self, id: RentalId) -> Result<(), ApiError>;

    /// Player-listed vacant units in the bbox.
    async fn listed_in_bbox(
        &mut self,
        bbox: BBox,
        max_rent: Option<Coins>,
        min_area: Option<f64>,
    ) -> Result<Vec<Rental>, ApiError>;

    /// Aggregated player listings. Coordinates are the snapped cell origin.
    async fn clusters_in_bbox(
        &mut self,
        bbox: BBox,
        grid_deg: f64,
        max_rent: Option<Coins>,
        min_area: Option<f64>,
    ) -> Result<Vec<ClusterBody>, ApiError>;

    /// Residential and mixed buildings in the bbox with no holding, up to `limit`.
    async fn npc_residential(&mut self, bbox: BBox, limit: i64) -> Result<Vec<PlotSnap>, ApiError>;

    /// NPC buildings a player could buy, cheapest unknown until priced.
    async fn buyable_plots(&mut self, bbox: BBox, limit: i64) -> Result<Vec<PlotSnap>, ApiError>;

    /// Insert a mortgage.
    async fn insert_mortgage(&mut self, mortgage: Mortgage) -> Result<(), ApiError>;

    /// Mortgages for an account.
    async fn mortgages_for(&mut self, account: AccountId) -> Result<Vec<Mortgage>, ApiError>;

    /// Mark a mortgage repaid and zero its balance.
    async fn repay_mortgage(&mut self, id: MortgageId) -> Result<(), ApiError>;

    /// Stored deposit APR, when the row exists.
    async fn deposit_apr(&mut self, account: AccountId) -> Result<Option<f64>, ApiError>;

    /// Mirror `deposit:` into `deposits.amount`.
    async fn set_deposit(
        &mut self,
        account: AccountId,
        amount: Coins,
        apr: f64,
    ) -> Result<(), ApiError>;

    /// Holdings of an account.
    async fn holdings_for(&mut self, account: AccountId) -> Result<Vec<Holding>, ApiError>;

    /// Units this account landlords, excluding ended rows.
    async fn landlord_rentals(&mut self, account: AccountId) -> Result<Vec<Rental>, ApiError>;

    /// Display name for a tenant, when the account exists.
    async fn display_name(&mut self, account: AccountId) -> Result<Option<String>, ApiError>;
}
