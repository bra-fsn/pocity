//! JSON bodies and rows the handlers share.
//!
//! Money fields are centi-coins. Timestamps are RFC 3339 UTC.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use terra_core::domain::{
    AccountId, BusinessCategory, BusinessId, BusinessStatus, CityId, CivicKind, DailySlot,
    Familiarity, Hobby, Housing, OpeningHours, PlotId, PlotKind, PlotStatus, PoiId, PriceLevel,
    Seniority, Training, TravelState,
};
use terra_core::domain::{Needs, Traits};

/// `POST /business`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OpenRequest {
    /// Owned plot.
    pub plot_id: String,
    /// [`BusinessCategory`] wire value.
    pub category: String,
    /// Name-builder ids, for example `{"adj":"sunny","noun":"bear"}`.
    pub name_parts: BTreeMap<String, String>,
}

/// `PATCH /business/{id}`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PatchBusinessRequest {
    /// `budget`, `standard`, or `premium`.
    pub price_level: Option<String>,
    /// `day`, `evening`, or `late`.
    pub hours: Option<String>,
    /// Headcount, including hired players.
    pub staff: Option<i64>,
}

/// `POST /business/{id}/hire`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HireRequest {
    /// Player to employ.
    pub account_id: AccountId,
    /// Centi-coins per hour.
    pub wage_per_hour: i64,
}

/// `POST /business/{id}/fire`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FireRequest {
    /// Employee to dismiss.
    pub account_id: AccountId,
}

/// `POST /avatar/nudge`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NudgeRequest {
    /// POI id or business id.
    pub place_id: String,
}

/// `POST /avatar/travel/quote` and `POST /avatar/travel`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TravelRequest {
    /// Destination city.
    pub to_city_id: i64,
    /// Required for booking, absent on a quote.
    pub mode: Option<String>,
    /// The fare the player was quoted, in centi-coins. A booking that would
    /// cost more is refused with `price_changed`.
    #[serde(default)]
    pub max_fare: Option<i64>,
}

/// `POST /avatar/training`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrainingRequest {
    /// Profession id from `professions.yaml`.
    pub profession: String,
}

/// `PATCH /avatar`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PatchAvatarRequest {
    /// Hobby ids. At most `bond.max_hobbies`.
    pub hobbies: Option<Vec<String>>,
    /// Centi-coins, from 0 up to the configured share of the daily wage.
    pub daily_budget: Option<i64>,
}

/// `POST /avatar/choices/{slot}`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChooseRequest {
    /// One of today's option ids.
    pub option_id: String,
}

/// Business JSON, with owner-only fields flattened in when present.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct BusinessOut {
    /// Business id.
    pub business_id: BusinessId,
    /// Plot the business occupies.
    pub plot_id: PlotId,
    /// Category.
    pub category: BusinessCategory,
    /// Name-builder ids.
    pub name_parts: BTreeMap<String, String>,
    /// Price band.
    pub price_level: PriceLevel,
    /// Opening preset.
    pub hours: OpeningHours,
    /// Staff cap in use.
    pub staff: i32,
    /// Quality in 0..=1.
    pub quality: f64,
    /// `open` or `closed`.
    pub status: BusinessStatus,
    /// Present for the owner.
    #[serde(flatten)]
    pub owner: Option<OwnerBlock>,
    /// Next tick hour. Present on `PATCH`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_from: Option<DateTime<Utc>>,
}

/// Owner-only business fields.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct OwnerBlock {
    /// Sum of `business_hourly` for the current local day.
    pub today: Today,
    /// Days that have rows, oldest first, at most 30.
    pub series_30d: Vec<SeriesPoint>,
    /// i18n key, or null when no hint matches.
    pub hint_key: Option<String>,
    /// Hint parameters. Empty object when the hint has none.
    pub hint_params: Option<Value>,
    /// Familiarity rows at regular or above.
    pub regulars: i64,
}

/// Today's books.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Today {
    /// Customers.
    pub customers: i64,
    /// Centi-coins.
    pub revenue: i64,
    /// Centi-coins.
    pub costs: i64,
    /// `revenue - costs`.
    pub profit: i64,
}

/// One day of the 30-day chart.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct SeriesPoint {
    /// Local date.
    pub day: NaiveDate,
    /// Centi-coins.
    pub revenue: i64,
    /// Centi-coins.
    pub costs: i64,
}

/// One travel mode.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct QuoteOut {
    /// Mode.
    pub mode: terra_core::domain::TravelMode,
    /// Centi-coins.
    pub fare: i64,
    /// Real seconds after the speed-up.
    pub duration_s: i64,
}

/// A daily-choice option.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ChoiceOption {
    /// POI id or business id.
    pub id: String,
    /// `poi` or `business`.
    pub kind: String,
    /// Display name.
    pub name: String,
    /// Category or civic kind.
    pub category: String,
    /// Metres from the slot's anchor.
    pub distance_m: f64,
    /// Familiarity name.
    pub familiarity: Familiarity,
    /// Longitude.
    pub lon: f64,
    /// Latitude.
    pub lat: f64,
}

/// One slot for today.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct SlotOut {
    /// `morning` or `evening`.
    pub slot: DailySlot,
    /// Options stored for today.
    pub options: Vec<ChoiceOption>,
    /// Chosen option id, if the player already picked.
    pub chosen: Option<String>,
}

/// `POST /avatar/choices/{slot}` response.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ChosenOut {
    /// Slot.
    pub slot: DailySlot,
    /// Option id now stored.
    pub chosen: String,
}

/// One diary day.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct DiaryDay {
    /// Local date.
    pub day: NaiveDate,
    /// Raw facts. The client renders the text.
    pub facts: Vec<Value>,
}

/// A familiar place.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct PlaceOut {
    /// POI id or business id.
    pub place_id: String,
    /// Display name.
    pub name: String,
    /// Category or civic kind.
    pub category: String,
    /// Visit count.
    pub visits: i32,
    /// Stored familiarity level, 0..=3.
    pub level: i16,
    /// Longitude.
    pub lon: f64,
    /// Latitude.
    pub lat: f64,
}

/// City passport.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct PassportOut {
    /// City.
    pub city_id: CityId,
    /// Stamps collected that count toward completion.
    pub stamps: Vec<String>,
    /// Length of `bond.passport.stamps`.
    pub total: usize,
    /// Every configured stamp is collected.
    pub completed: bool,
}

/// A friendship at level 1 or above.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct FriendOut {
    /// The other account.
    pub account_id: AccountId,
    /// Their display name.
    pub display_name: String,
    /// Friendship level.
    pub level: i16,
    /// Times they have met.
    pub meets: i32,
}

/// Plot facts the services need. Registry plus holding plus zoning.
#[allow(dead_code)] // snapshot fields are filled from every row but only some are read
#[derive(Debug, Clone)]
pub(crate) struct PlotSnap {
    /// Plot id.
    pub plot_id: PlotId,
    /// Holding owner, if the plot is not NPC.
    pub owner: Option<AccountId>,
    /// Holding status, or `npc` when there is no holding.
    pub status: PlotStatus,
    /// City of the building centroid.
    pub city_id: CityId,
    /// Registry kind.
    pub kind: PlotKind,
    /// Footprint area.
    pub area_m2: f64,
    /// Storeys. Missing levels count as 1 for display only.
    pub levels: i32,
    /// Land-use class under the centroid.
    pub landuse: Option<String>,
    /// Civic kind, if this is a public building.
    pub civic_kind: Option<CivicKind>,
    /// Holding condition, or 1 when NPC.
    pub condition: f64,
    /// Admin freeze.
    pub frozen: bool,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
    /// City zoning. Empty allows every category.
    pub zoning: BTreeMap<String, Vec<String>>,
    /// IANA zone of the city.
    pub tz: String,
}

/// Account fields the services read.
#[allow(dead_code)] // snapshot fields are filled from every row but only some are read
#[derive(Debug, Clone)]
pub(crate) struct AccountSnap {
    /// Account.
    pub account_id: AccountId,
    /// Name-builder display name.
    pub display_name: String,
    /// Locale, used for business names.
    pub locale: String,
    /// Finished onboarding.
    pub onboarded: bool,
    /// Wallet balance in centi-coins.
    pub balance: i64,
}

/// Avatar row, with JSON columns parsed.
#[derive(Debug, Clone)]
pub(crate) struct AvatarSnap {
    /// Same id as the account.
    pub account_id: AccountId,
    /// City the avatar is in.
    pub city_id: CityId,
    /// Longitude.
    pub lon: f64,
    /// Latitude.
    pub lat: f64,
    /// Home plot, if they have one.
    pub home_plot_id: Option<PlotId>,
    /// Housing.
    pub housing: Housing,
    /// Profession id.
    pub profession: String,
    /// Seniority.
    pub seniority: Seniority,
    /// Hours worked.
    pub hours_worked: i32,
    /// School, if enrolled.
    pub training: Option<Training>,
    /// NPC workplace.
    pub workplace_poi_id: Option<PoiId>,
    /// Player employer.
    pub workplace_business_id: Option<BusinessId>,
    /// Centi-coins per hour when a player is the employer.
    pub wage_override: Option<i64>,
    /// Needs.
    pub needs: Needs,
    /// Trait weights.
    pub traits: Traits,
    /// Hobbies.
    pub hobbies: Vec<Hobby>,
    /// Centi-coins.
    pub daily_budget: i64,
    /// Inter-city trip.
    pub travel: Option<TravelState>,
    /// Current routine step, including nudges to a business id.
    pub activity: Option<Value>,
    /// Local date `nudges_today` belongs to.
    pub spent_day: Option<NaiveDate>,
    /// Nudges used on `spent_day`.
    pub nudges_today: i32,
    /// Discretionary spend on `spent_day`. Kept in step with the daily reset.
    pub spent_today: i64,
}

/// Player business row.
#[derive(Debug, Clone)]
pub(crate) struct BizSnap {
    /// Id.
    pub business_id: BusinessId,
    /// Plot.
    pub plot_id: PlotId,
    /// Owner.
    pub owner: AccountId,
    /// City.
    pub city_id: CityId,
    /// Category.
    pub category: BusinessCategory,
    /// Name parts.
    pub name_parts: BTreeMap<String, String>,
    /// Price band.
    pub price_level: PriceLevel,
    /// Hours.
    pub hours: OpeningHours,
    /// Staff.
    pub staff: i32,
    /// Quality.
    pub quality: f64,
    /// Status.
    pub status: BusinessStatus,
    /// Registry POI replaced while this business is open.
    pub origin_poi_id: Option<PoiId>,
}

/// One `business_hourly` row.
#[derive(Debug, Clone)]
pub(crate) struct HourSnap {
    /// Hour start, UTC.
    pub hour: DateTime<Utc>,
    /// Customers.
    pub customers: i32,
    /// Centi-coins.
    pub revenue: i64,
    /// Centi-coins.
    pub costs: i64,
}

/// A registry POI.
#[derive(Debug, Clone)]
pub(crate) struct PoiSnap {
    /// Id.
    pub poi_id: PoiId,
    #[allow(dead_code)]
    /// Building, if matched.
    pub plot_id: Option<PlotId>,
    /// OSM name. May be empty.
    pub name: Option<String>,
    /// Business category, if any.
    pub category: Option<BusinessCategory>,
    /// Civic kind, if any.
    pub civic_kind: Option<CivicKind>,
    /// Longitude.
    pub lon: f64,
    /// Latitude.
    pub lat: f64,
    /// City of the point.
    pub city_id: CityId,
}

/// City centre and levers the services need.
#[allow(dead_code)] // snapshot fields are filled from every row but only some are read
#[derive(Debug, Clone)]
pub(crate) struct CitySnap {
    /// Id.
    pub city_id: CityId,
    /// Local name.
    pub name: String,
    /// IANA zone.
    pub tz: String,
    /// Centre longitude.
    pub lon: f64,
    /// Centre latitude.
    pub lat: f64,
    /// ISO country.
    pub country: String,
    /// Wage index.
    pub wage_index: f64,
    /// Zoning.
    pub zoning: BTreeMap<String, Vec<String>>,
}

/// A place the choice generator can offer.
#[allow(dead_code)] // snapshot fields are filled from every row but only some are read
#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    /// POI id or business id.
    pub id: String,
    /// `poi` or `business`.
    pub kind: String,
    /// Display name.
    pub name: String,
    /// Category or civic kind.
    pub category: String,
    /// Longitude.
    pub lon: f64,
    /// Latitude.
    pub lat: f64,
    /// City.
    pub city_id: CityId,
    /// Visits by this avatar.
    pub visits: i32,
}
