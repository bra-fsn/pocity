//! Domain types shared by the API, the tick, and the database.
//!
//! Names and wire spellings match `docs/reference/contracts/domain.md`. `SQL`
//! stores the `Display` form of each enum. `JSON` uses the same `snake_case`
//! strings. Identifiers and [`Coins`](money::Coins) are newtypes.

mod avatar;
mod enums;
mod ids;
mod ledger;
mod money;
mod time;

pub use avatar::{Activity, LonLat, Needs, Training, Traits, TravelState};
pub use enums::{
    ActivityKind, AuctionKind, AuctionStatus, BusinessCategory, BusinessStatus, CivicKind,
    DailySlot, ElectionPhase, Familiarity, HazardKind, Hobby, Housing, Lever, Mood, Need, NpcOwner,
    OpeningHours, PlotKind, PlotStatus, PriceLevel, RentalStatus, Seniority, Trait, TravelMode,
    UnknownEnum, Workplace, parse_workplace,
};
pub use ids::{
    AccountId, AuctionId, BusinessId, CityId, ElectionId, IdParseError, MortgageId, PlotId, PoiId,
    ProposalId, RentalId, TxId,
};
pub use ledger::{LedgerAccount, LedgerKind, LedgerParseError};
pub use money::{Coins, MoneyError};
pub use time::GameHour;
