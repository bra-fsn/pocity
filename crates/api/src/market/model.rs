//! Rows and wire shapes for the market service.
//!
//! Amounts on the wire are centi-coins. These structs are the in-memory
//! view the handlers use; `terra-db` rows are mapped onto them in `live`.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use terra_core::domain::{
    AccountId, AuctionId, AuctionKind, AuctionStatus, CityId, Coins, Housing, MortgageId, PlotId,
    PlotKind, PlotStatus, RentalId, RentalStatus,
};

/// West, south, east, north in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BBox {
    /// Western longitude.
    pub west: f64,
    /// Southern latitude.
    pub south: f64,
    /// Eastern longitude.
    pub east: f64,
    /// Northern latitude.
    pub north: f64,
}

/// Registry building plus the fields the value formula reads.
#[derive(Debug, Clone, PartialEq)]
pub struct PlotSnap {
    /// Building id.
    pub plot_id: PlotId,
    /// Containing city. Missing when the centroid falls outside every city.
    pub city_id: Option<CityId>,
    /// Registry class.
    pub kind: PlotKind,
    /// Footprint area in square metres.
    pub area_m2: f64,
    /// Building height in metres. Zero when the registry has none.
    pub height_m: f64,
    /// Storeys, at least 1.
    pub levels: i32,
    /// Condition in 0..=1. NPC plots use 1 until a holding exists.
    pub condition: f64,
    /// Hazard damage in 0..=1.
    pub damage: f64,
    /// Floors the owner has added.
    pub floors_added: i32,
    /// Cosmetic quality steps.
    pub quality_level: i32,
    /// Ground slope in degrees.
    pub slope_deg: f64,
    /// Distance from the city centre in kilometres.
    pub distance_to_center_km: f64,
    /// Extra floors are allowed only when this is true.
    pub buildable: bool,
    /// Set when the building is a public facility.
    pub civic_kind: Option<String>,
    /// Primary business category, when the registry has one.
    pub category: Option<String>,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
    /// Street address, when the registry has one.
    pub address: Option<String>,
    /// True when no holding row exists. The live quote then uses the NPC condition.
    pub npc: bool,
}

/// One `game.holdings` row the market handlers lock.
#[derive(Debug, Clone, PartialEq)]
pub struct Holding {
    /// Building id.
    pub plot_id: PlotId,
    /// Owner. Null only for a landmark reservation.
    pub owner: Option<AccountId>,
    /// `owned`, `bankrupt`, or `landmark`.
    pub status: PlotStatus,
    /// City copied at acquisition.
    pub city_id: CityId,
    /// When the current owner acquired it.
    pub acquired_at: DateTime<Utc>,
    /// Price paid, in centi-coins.
    pub acquired_price: Coins,
    /// Condition in 0..=1.
    pub condition: f64,
    /// Hazard damage in 0..=1.
    pub damage: f64,
    /// Floors added by owners.
    pub floors_added: i32,
    /// Cosmetic level.
    pub quality_level: i32,
    /// Style preset payload. Preset ids only.
    pub style: Value,
    /// Whether the tick insures repairs.
    pub insured: bool,
    /// Unpaid property tax.
    pub tax_arrears: Coins,
    /// When arrears started.
    pub arrears_since: Option<DateTime<Utc>>,
    /// Set when an admin freeze blocks mutations.
    pub frozen: bool,
}

/// City levers and the registry facts the value formula needs.
#[derive(Debug, Clone, PartialEq)]
pub struct CitySnap {
    /// Municipality id.
    pub city_id: CityId,
    /// ISO country code.
    pub country: String,
    /// IANA time zone name.
    pub tz: String,
    /// Population after the area fallback.
    pub population: f64,
    /// Area in square kilometres. Used when population is missing.
    pub area_km2: f64,
    /// Player members.
    pub members: i64,
    /// Compounded price level.
    pub price_index: f64,
    /// Compounded wage level.
    pub wage_index: f64,
    /// Share of units standing empty.
    pub vacancy_rate: f64,
    /// Property tax as a fraction of value per year.
    pub property_tax_rate: f64,
    /// Sales tax as a fraction of revenue.
    pub sales_tax_rate: f64,
    /// Centre longitude.
    pub center_lon: f64,
    /// Centre latitude.
    pub center_lat: f64,
}

/// Avatar fields the market handlers read.
#[derive(Debug, Clone, PartialEq)]
pub struct AvatarSnap {
    /// Account id.
    pub account_id: AccountId,
    /// City the avatar is in.
    pub city_id: CityId,
    /// Current longitude.
    pub lon: f64,
    /// Current latitude.
    pub lat: f64,
    /// Home plot, when they have one.
    pub home_plot_id: Option<PlotId>,
    /// How they house themselves.
    pub housing: Housing,
    /// Workplace POI, when they have an NPC job.
    pub workplace_poi_id: Option<String>,
}

/// NPC or player quote for one building.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quote {
    /// Price a player pays an NPC, in centi-coins.
    pub buy: Coins,
    /// Price an NPC pays the owner, after the quick-resale rule.
    pub sell_back: Coins,
    /// Whole-building rent per local day.
    pub rent_per_day: Coins,
}

/// Mortgage terms offered against a value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MortgageOffer {
    /// Maximum principal, in centi-coins.
    pub max_principal: Coins,
    /// Annual rate as a fraction.
    pub apr: f64,
    /// Annuity payment per day, in centi-coins.
    pub payment_per_day: Coins,
}

/// Open or historical mortgage row.
#[derive(Debug, Clone, PartialEq)]
pub struct Mortgage {
    #[allow(clippy::struct_field_names)]
    /// Row id.
    pub mortgage_id: MortgageId,
    /// Borrower.
    pub account_id: AccountId,
    /// Pledged building.
    pub plot_id: PlotId,
    /// Original principal.
    pub principal: Coins,
    /// Outstanding balance.
    pub balance: Coins,
    /// Annual rate as a fraction.
    pub apr: f64,
    /// Contractual daily payment.
    pub payment_per_day: Coins,
    /// Days the daily payment was missed.
    pub missed_days: i16,
    /// `active`, `repaid`, or `defaulted`.
    pub status: String,
}

/// One P2P ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// Building.
    pub plot_id: PlotId,
    /// Seller.
    pub seller: AccountId,
    /// Ask in centi-coins.
    pub ask_price: Coins,
}

/// Auction header.
#[derive(Debug, Clone, PartialEq)]
pub struct Auction {
    #[allow(clippy::struct_field_names)]
    /// Auction id.
    pub auction_id: AuctionId,
    /// Building.
    pub plot_id: PlotId,
    /// City.
    pub city_id: CityId,
    /// Fire sale or city auction.
    pub kind: AuctionKind,
    /// Floor price.
    pub min_bid: Coins,
    /// When bidding opened.
    pub starts_at: DateTime<Utc>,
    /// When bidding closes.
    pub ends_at: DateTime<Utc>,
    /// Lifecycle.
    pub status: AuctionStatus,
    /// Centroid longitude, filled for bbox listings.
    pub lon: f64,
    /// Centroid latitude, filled for bbox listings.
    pub lat: f64,
}

/// One bidder's current escrowed offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bid {
    /// Bidder.
    pub bidder: AccountId,
    /// Escrowed amount.
    pub amount: Coins,
    /// When it was placed.
    pub placed_at: DateTime<Utc>,
}

/// A rental unit.
#[derive(Debug, Clone, PartialEq)]
pub struct Rental {
    #[allow(clippy::struct_field_names)]
    /// Unit id.
    pub rental_id: RentalId,
    /// Building.
    pub plot_id: PlotId,
    /// City.
    pub city_id: CityId,
    /// Player landlord. Null means an NPC landlord.
    pub landlord: Option<AccountId>,
    /// Player tenant. Null when vacant or when the tenant is an NPC.
    pub tenant: Option<AccountId>,
    /// True when an NPC occupies the unit.
    pub tenant_npc: bool,
    /// Unit index, starting at 1.
    pub unit_no: i16,
    /// Rent per local day.
    pub rent_per_day: Coins,
    /// Unit area in square metres.
    pub area_m2: f64,
    /// Lifecycle.
    pub status: RentalStatus,
    /// Missed daily charges.
    pub failed_days: i16,
    /// Centroid longitude, when the row was loaded for search.
    pub lon: f64,
    /// Centroid latitude, when the row was loaded for search.
    pub lat: f64,
}

/// What a successful mutation changed, so the route can publish events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// City of the plot, when there is one.
    pub city_id: Option<CityId>,
    /// Plot the mutation touched.
    pub plot_id: Option<PlotId>,
    /// Public city event, when the map should refresh.
    pub event: Option<CityEventKind>,
    /// True when the caller's avatar row changed.
    pub avatar_changed: bool,
    /// True when holdings or the wallet changed.
    pub holdings_changed: bool,
    /// Previous high bidder, when this bid replaced them.
    pub outbid: Option<Outbid>,
}

/// City-event `kind` values this task publishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CityEventKind {
    /// A building changed hands.
    PlotSold,
    /// A P2P ask was created.
    PlotListed,
    /// A P2P ask was withdrawn.
    PlotUnlisted,
    /// A player moved into a unit.
    Rented,
    /// A landlord published vacant units.
    RentalListed,
}

impl CityEventKind {
    /// Wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PlotSold => "plot_sold",
            Self::PlotListed => "plot_listed",
            Self::PlotUnlisted => "plot_unlisted",
            Self::Rented => "rented",
            Self::RentalListed => "rental_listed",
        }
    }
}

/// Notification for the bidder who is no longer winning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outbid {
    /// Account to notify.
    pub account: AccountId,
    /// Auction.
    pub auction_id: AuctionId,
    /// Building.
    pub plot_id: PlotId,
    /// New high bid.
    pub top_bid: Coins,
}

impl Outcome {
    /// An outcome with no public event.
    #[must_use]
    pub fn quiet(city_id: Option<CityId>, plot_id: Option<PlotId>) -> Self {
        Self {
            city_id,
            plot_id,
            event: None,
            avatar_changed: false,
            holdings_changed: true,
            outbid: None,
        }
    }
}

/// `GET /market/quote/{plot_id}`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QuoteBody {
    /// NPC buy price, centi-coins.
    pub buy: i64,
    /// NPC sell-back price, centi-coins.
    pub sell_back: i64,
    /// Loan offered against the value.
    pub mortgage: MortgageBody,
}

/// Mortgage block nested in a quote.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MortgageBody {
    /// Maximum principal, centi-coins.
    pub max_principal: i64,
    /// Annual rate as a fraction.
    pub apr: f64,
    /// Daily annuity, centi-coins.
    pub payment_per_day: i64,
}

/// One open auction in a bbox.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AuctionBody {
    /// Auction id.
    pub auction_id: Uuid,
    /// Building.
    pub plot_id: String,
    /// `fire_sale` or `city_auction`.
    pub kind: String,
    /// Floor price, centi-coins.
    pub min_bid: i64,
    /// High bid, when someone has bid.
    pub top_bid: Option<i64>,
    /// Close time.
    pub ends_at: DateTime<Utc>,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
}

/// `POST /auctions/{id}/bids`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BidBody {
    /// Auction id.
    pub auction_id: Uuid,
    /// This bidder's escrowed amount.
    pub my_bid: i64,
    /// Current high bid.
    pub top_bid: i64,
    /// Close time.
    pub ends_at: DateTime<Utc>,
}

/// Rental search. Exactly one of the two lists is present.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RentalSearch {
    /// Set when the bbox diagonal is over 3 km.
    pub clusters: Option<Vec<ClusterBody>>,
    /// Set when the bbox is small enough to list units.
    pub items: Option<Vec<RentalItemBody>>,
}

/// One grid cell of vacant units.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClusterBody {
    /// Cell longitude.
    pub lon: f64,
    /// Cell latitude.
    pub lat: f64,
    /// Vacant units in the cell.
    pub count: u32,
    /// Cheapest unit, centi-coins.
    pub min_rent: i64,
    /// Dearest unit, centi-coins.
    pub max_rent: i64,
}

/// One vacant unit.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RentalItemBody {
    /// Present for a player listing. Absent for a computed NPC vacancy.
    pub rental_id: Option<Uuid>,
    /// Building.
    pub plot_id: String,
    /// Unit index. Present for both player and NPC units.
    pub unit_no: Option<i16>,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
    /// Rent per day, centi-coins.
    pub rent_per_day: i64,
    /// Unit area in square metres.
    pub area_m2: f64,
    /// True when the landlord is an NPC.
    pub npc: bool,
}

/// `POST /rentals/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedUnits {
    /// New vacant unit ids.
    pub rental_ids: Vec<Uuid>,
}

/// `GET /rentals/mine`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MyRentals {
    /// The unit the caller lives in.
    pub as_tenant: Option<RentalBody>,
    /// Units the caller is landlord of.
    pub as_landlord: Vec<RentalBody>,
}

/// One rental in `GET /rentals/mine`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RentalBody {
    /// Unit id.
    pub rental_id: Uuid,
    /// Building.
    pub plot_id: String,
    /// Unit index.
    pub unit_no: i16,
    /// Unit area.
    pub area_m2: f64,
    /// Rent per day, centi-coins.
    pub rent_per_day: i64,
    /// `listed`, `occupied`, or `ended`.
    pub status: String,
    /// True when an NPC is the tenant.
    pub tenant_npc: bool,
    /// Player tenant, when there is one.
    pub tenant: Option<TenantBody>,
    /// Missed daily charges.
    pub failed_days: i16,
}

/// Display name of a tenant. The route fills the name from `terra-db`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TenantBody {
    /// Display name.
    pub display_name: String,
}

/// `GET /holdings`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HoldingBody {
    /// Building.
    pub plot_id: String,
    /// Holding status.
    pub status: String,
    /// Market value, centi-coins.
    pub value: i64,
    /// Condition in 0..=1.
    pub condition: f64,
    /// Hazard damage in 0..=1.
    pub damage: f64,
    /// Insurance flag.
    pub insured: bool,
    /// Unpaid tax, centi-coins.
    pub tax_arrears: i64,
    /// When arrears started.
    pub arrears_since: Option<DateTime<Utc>>,
    /// Floors the owner has added.
    pub floors_added: i32,
    /// Cosmetic level.
    pub quality_level: i32,
    /// Style preset payload.
    pub style: Value,
    /// P2P ask, when listed.
    pub listing: Option<AskBody>,
    /// Units on the building.
    pub rentals: Vec<HoldingUnitBody>,
}

/// Ask nested in a holding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AskBody {
    /// Ask, centi-coins.
    pub ask_price: i64,
}

/// Unit nested in a holding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HoldingUnitBody {
    /// Unit id.
    pub rental_id: Uuid,
    /// Unit index.
    pub unit_no: i16,
    /// Lifecycle.
    pub status: String,
    /// True when an NPC occupies it.
    pub tenant_npc: bool,
    /// Rent per day, centi-coins.
    pub rent_per_day: i64,
}

/// `GET /bank/mortgages`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MortgageRowBody {
    /// Row id.
    pub mortgage_id: Uuid,
    /// Pledged building.
    pub plot_id: String,
    /// Original principal, centi-coins.
    pub principal: i64,
    /// Outstanding balance, centi-coins.
    pub balance: i64,
    /// Annual rate as a fraction.
    pub apr: f64,
    /// Daily payment, centi-coins.
    pub payment_per_day: i64,
    /// Missed days.
    pub missed_days: i16,
    /// `active`, `repaid`, or `defaulted`.
    pub status: String,
}

/// `GET /market/buyable`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BuyableBody {
    /// Building.
    pub plot_id: String,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
    /// NPC buy price, centi-coins.
    pub buy: i64,
    /// Footprint area.
    pub area_m2: f64,
    /// Registry class.
    pub kind: String,
}

/// Wallet mirror used by deposit tests. The HTTP response goes through `views`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WalletBody {
    /// `player:` balance.
    pub balance: i64,
    /// `escrow:` balance.
    pub escrow: i64,
    /// `deposit:` balance.
    pub deposit: i64,
}
