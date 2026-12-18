//! Shared stage context.
//!
//! One [`CityCtx`] lives for a single city-hour, inside one database transaction.
//! Stages mutate it in place. The pipeline posts [`crate::LedgerBatch`] after each stage.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use futures::future::BoxFuture;
use serde::Serialize;
use serde_json::Value;
use terra_core::cel::CompiledBundle;
use terra_core::config_watch::CityLevers;
use terra_core::domain::{
    AccountId, ActivityKind, BusinessCategory, BusinessId, CityId, CivicKind, Coins, Hobby,
    Housing, LedgerAccount, LedgerKind, Needs, OpeningHours, PriceLevel, ProposalId, Seniority,
    Traits, TravelState,
};
use terra_core::reality::RealitySnapshot;

use crate::ledger::LedgerBatch;

/// The database transaction that wraps one city-hour.
pub type Tx = terra_db::Tx<'static>;

/// Why a worker should not treat the job as a hard failure.
#[derive(Debug, thiserror::Error)]
pub enum JobError {
    /// Hour H−1 has a row that is not `done`.
    #[error("previous hour is not done")]
    WaitPrevious,
    /// Another worker still holds this city-hour.
    #[error("city hour is already running")]
    Busy,
    /// The job failed and the transaction was rolled back.
    #[error(transparent)]
    Failed(#[from] anyhow::Error),
}

/// Result of one city-hour attempt.
#[derive(Debug)]
pub enum HourOutcome {
    /// Stages committed.
    Done {
        /// Metrics stored on `city_hourly` and published on `world.tick.done`.
        metrics: CityMetrics,
        /// Wall time spent inside the transaction.
        duration: std::time::Duration,
    },
    /// `tick_runs` was already `done`.
    Skipped,
}

/// Local civil time for the game hour, in the city's zone.
#[derive(Debug, Clone, Copy)]
pub struct LocalTime {
    /// Local hour, 0..=23.
    pub hour: u8,
    /// ISO weekday, Monday = 1.
    pub weekday: u8,
    /// Local calendar date.
    pub date: NaiveDate,
    /// True on the first game hour whose local date is new: the hour that
    /// runs the day's work (rent, taxes, mortgages, bankruptcy, elections).
    ///
    /// Normally local hour 0. When a zone skips midnight (a spring-forward at
    /// 00:00) it is the first hour after the gap, and when midnight repeats
    /// (a fall-back) only the first of the two. Each local date therefore runs
    /// its daily work exactly once.
    pub daily: bool,
    /// True when `routine.holidays` lists this month-day for the country.
    pub is_holiday: bool,
}

/// Registry city plus the `city_state` row and the population used for demand.
#[derive(Debug, Clone)]
pub struct CityFacts {
    /// City id.
    pub id: CityId,
    /// Local name.
    pub name: String,
    /// ISO country code.
    pub country: String,
    /// IANA time zone.
    pub tz: String,
    /// Centre longitude.
    pub lon: f64,
    /// Centre latitude.
    pub lat: f64,
    /// People, or the area fallback from the domain contract.
    pub population: f64,
    /// Geodesic area in square kilometres.
    pub area_km2: f64,
    /// `city_state.members`.
    pub members: i32,
    /// Compounded price level.
    pub price_index: f64,
    /// Compounded wage level.
    pub wage_index: f64,
    /// Fraction of rental units empty.
    pub vacancy_rate: f64,
    /// Yearly property-tax fraction.
    pub property_tax_rate: f64,
    /// Sales-tax fraction.
    pub sales_tax_rate: f64,
    /// Same id as [`Self::id`]. The civic stage reads this name.
    pub city_id: CityId,
    /// Council budget split from `city_state.budget`.
    pub budget: Value,
    /// `city_state.budget_effects`.
    pub budget_effects: Value,
}

/// One avatar loaded for this city-hour.
#[derive(Debug, Clone)]
pub struct AvatarRow {
    /// Account id.
    pub account_id: AccountId,
    /// `accounts.status = suspended`. Mutations are skipped.
    pub suspended: bool,
    /// Current city.
    pub city_id: CityId,
    /// Longitude.
    pub lon: f64,
    /// Latitude.
    pub lat: f64,
    /// Home plot, when the avatar has one.
    pub home_plot_id: Option<String>,
    /// Housing.
    pub housing: Housing,
    /// Profession id.
    pub profession: String,
    /// Seniority.
    pub seniority: Seniority,
    /// Hours worked in the current profession.
    pub hours_worked: i32,
    /// School the avatar is attending.
    pub training: Option<terra_core::domain::Training>,
    /// NPC workplace POI.
    pub workplace_poi_id: Option<String>,
    /// Player-business workplace.
    pub workplace_business_id: Option<BusinessId>,
    /// Centi-coins per hour when a player employs them.
    pub wage_override: Option<i64>,
    /// Needs.
    pub needs: Needs,
    /// Trait weights.
    pub traits: Traits,
    /// Hobbies.
    pub hobbies: Vec<Hobby>,
    /// Discretionary cap for the local day, in centi-coins.
    pub daily_budget: i64,
    /// In-progress trip.
    pub travel: Option<TravelState>,
    /// Current routine step.
    pub activity_kind: Option<ActivityKind>,
    /// Place id for the step: a POI id or a business UUID.
    pub activity_place: Option<String>,
    /// Step longitude.
    pub activity_lon: f64,
    /// Step latitude.
    pub activity_lat: f64,
    /// When the step ends.
    pub activity_until: Option<DateTime<Utc>>,
    /// Local date `spent_today` belongs to.
    pub spent_day: Option<NaiveDate>,
    /// Centi-coins spent today.
    pub spent_today: i64,
    /// Nudges used today.
    pub nudges_today: i16,
    /// Still travelling after the travel stage. Later stages skip them.
    pub in_transit: bool,
    /// Training finished during this hour, so wages still pay the part-time rate.
    pub just_graduated: bool,
    /// Write this row back in `finalize`.
    pub dirty: bool,
    /// The row as loaded. `finalize` writes the difference to it, not the
    /// whole row, so a change the api made meanwhile is not overwritten.
    pub base: Option<std::sync::Arc<AvatarRow>>,
}

impl AvatarRow {
    /// Suspended accounts and travellers do not take part in life stages.
    #[must_use]
    pub const fn skips_life(&self) -> bool {
        self.suspended || self.in_transit
    }
}

/// An open player business in the city, or a workplace referenced by an avatar.
#[derive(Debug, Clone)]
pub struct BusinessRow {
    /// Business id.
    pub business_id: BusinessId,
    /// Plot.
    pub plot_id: String,
    /// Owner account.
    pub owner: AccountId,
    /// Category.
    pub category: BusinessCategory,
    /// Price band.
    pub price_level: PriceLevel,
    /// Opening preset.
    pub hours: OpeningHours,
    /// Staff count.
    pub staff: i32,
    /// Quality, 0..=1.
    pub quality: f64,
    /// POI this business replaced, if any.
    pub origin_poi_id: Option<String>,
    /// Centroid longitude.
    pub lon: f64,
    /// Centroid latitude.
    pub lat: f64,
    /// `holdings.frozen`. False when the column is absent.
    pub frozen: bool,
}

/// A registry POI or a player business the routine can visit.
#[derive(Debug, Clone)]
pub struct Place {
    /// POI id or business UUID.
    pub id: String,
    /// Business category, when the place sells something.
    pub category: Option<BusinessCategory>,
    /// Civic kind.
    pub civic_kind: Option<CivicKind>,
    /// OSM key.
    pub osm_key: String,
    /// OSM value.
    pub osm_value: String,
    /// Longitude.
    pub lon: f64,
    /// Latitude.
    pub lat: f64,
    /// Set when a player runs this place.
    pub business_id: Option<BusinessId>,
    /// Owner, for a player business.
    pub owner: Option<AccountId>,
    /// Price band. NPC places use standard.
    pub price_level: PriceLevel,
    /// Opening preset for a player business. NPC places use the category profile.
    pub hours: Option<OpeningHours>,
    /// Plot is frozen.
    pub frozen: bool,
    /// Outdoor place (park, viewpoint, garden).
    pub outdoor: bool,
}

/// An NPC competitor built from a registry POI. Taken-over POIs are excluded.
#[derive(Debug, Clone)]
pub struct Competitor {
    /// POI id.
    pub place_id: String,
    /// Category.
    pub category: BusinessCategory,
    /// Longitude.
    pub lon: f64,
    /// Latitude.
    pub lat: f64,
}

/// Familiarity stored for one account and place.
#[derive(Debug, Clone, Copy)]
pub struct VisitState {
    /// Visits before this hour.
    pub visits: i32,
    /// Level before this hour.
    pub level: i16,
}

/// A friendship row. `a` < `b` by UUID order.
#[derive(Debug, Clone, Copy)]
pub struct FriendState {
    /// Meetings before this hour.
    pub meets: i32,
    /// Level before this hour.
    pub level: i16,
}

/// Weather at the city centre, decoded by `terra-core`. A missing frame is
/// [`WeatherSample::clear`].
pub use terra_core::economy::inputs::WeatherSample;

/// The weather fields stored in the hourly metrics.
#[derive(Debug, Clone, Serialize)]
pub struct MetricsWeather {
    /// Cloud fraction, 0..=1.
    pub cloud: f64,
    /// Precipitation, millimetres per hour. Serialized as `precip`.
    #[serde(rename = "precip")]
    pub precip_mm_h: f64,
    /// Precipitation type: 0 none, 1 rain, 2 snow, 3 ice. Serialized as `type`.
    #[serde(rename = "type")]
    pub type_code: u8,
    /// Temperature in celsius.
    pub temp_c: f64,
}

impl From<&WeatherSample> for MetricsWeather {
    fn from(sample: &WeatherSample) -> Self {
        Self {
            cloud: sample.cloud,
            precip_mm_h: sample.precip_mm_h,
            type_code: sample.precip_type,
            temp_c: sample.temp_c,
        }
    }
}

/// `game.city_hourly.metrics` and the body of `world.tick.done`.
#[derive(Debug, Clone, Serialize)]
pub struct CityMetrics {
    /// Council/member count.
    pub members: i64,
    /// Avatars whose city is this one after travel.
    pub avatars_present: i64,
    /// Price index.
    pub price_index: f64,
    /// Wage index.
    pub wage_index: f64,
    /// Centi-coins of wages posted this hour.
    pub wages_paid: i64,
    /// NPC customers' spend at player businesses. The business stage fills this.
    pub npc_spend_at_players: i64,
    /// Player spend at NPC places.
    pub player_spend_at_npc: i64,
    /// Player spend at player businesses.
    pub player_spend_at_players: i64,
    /// Rent collected. The rent stage fills this.
    pub rent_paid: i64,
    /// Taxes collected. The tax stage fills this.
    pub taxes_collected: i64,
    /// Upkeep burned.
    pub upkeep: i64,
    /// Repair spend.
    pub repairs: i64,
    /// Open businesses.
    pub business_count: i64,
    /// Sum of business profits.
    pub business_profit_total: i64,
    /// P2P listings in the city.
    pub listings: i64,
    /// Open auctions.
    pub auctions_open: i64,
    /// Vacancy rate.
    pub vacancy_rate: f64,
    /// Bankrupt holdings.
    pub bankrupt_plots: i64,
    /// Weather sample, without the thunder field.
    pub weather: MetricsWeather,
}

impl CityMetrics {
    /// Zero money counters and the supplied indexes.
    #[must_use]
    pub fn empty(city: &CityFacts, weather: &WeatherSample) -> Self {
        Self {
            members: i64::from(city.members),
            avatars_present: 0,
            price_index: city.price_index,
            wage_index: city.wage_index,
            wages_paid: 0,
            npc_spend_at_players: 0,
            player_spend_at_npc: 0,
            player_spend_at_players: 0,
            rent_paid: 0,
            taxes_collected: 0,
            upkeep: 0,
            repairs: 0,
            business_count: 0,
            business_profit_total: 0,
            listings: 0,
            auctions_open: 0,
            vacancy_rate: city.vacancy_rate,
            bankrupt_plots: 0,
            weather: MetricsWeather::from(weather),
        }
    }
}

/// A row the worker publishes on `city.<id>.event` after commit.
#[derive(Debug, Clone)]
pub struct CityEvent {
    /// Event kind.
    pub kind: String,
    /// Plot, when the event has one.
    pub plot_id: Option<String>,
    /// Business id text, when the event has one.
    pub business_id: Option<String>,
    /// Proposal, when the event has one.
    pub proposal_id: Option<ProposalId>,
    /// Extra JSON.
    pub data: Value,
}

/// A notification inserted into `game.notifications` before publish.
#[derive(Debug, Clone)]
pub struct Notice {
    /// Recipient.
    pub account: AccountId,
    /// Kind.
    pub kind: String,
    /// Payload.
    pub payload: Value,
}

impl From<(AccountId, String, Value)> for Notice {
    fn from((account, kind, payload): (AccountId, String, Value)) -> Self {
        Self {
            account,
            kind,
            payload,
        }
    }
}

/// A notification row a lifecycle function wrote already.
#[derive(Debug, Clone)]
pub struct InsertedNotice {
    /// Recipient.
    pub account: AccountId,
    /// Row id.
    pub id: uuid::Uuid,
    /// Kind.
    pub kind: String,
    /// Payload.
    pub payload: Value,
}

/// Notification queue. Stages push either a [`Notice`] or `(account, kind, payload)`.
#[derive(Debug, Default)]
pub struct NotifyQueue {
    items: Vec<Notice>,
}

impl NotifyQueue {
    /// Appends one notification.
    pub fn push(&mut self, notice: impl Into<Notice>) {
        self.items.push(notice.into());
    }

    /// Keeps only the notifications `keep` accepts.
    pub fn retain(&mut self, keep: impl FnMut(&Notice) -> bool) {
        self.items.retain(keep);
    }

    /// The queued rows.
    #[must_use]
    pub fn as_slice(&self) -> &[Notice] {
        &self.items
    }
}

/// One ordered step of a city-hour.
pub trait Stage: Send + Sync {
    /// Stable stage name. It is part of the ledger idempotency key.
    fn name(&self) -> &'static str;

    /// Runs the stage. Implementations return `Box::pin(async move { ... })`.
    fn run<'a>(&'a self, ctx: &'a mut CityCtx) -> BoxFuture<'a, anyhow::Result<()>>;
}

/// Everything a stage can see for one city-hour.
pub struct CityCtx {
    /// The open transaction.
    pub tx: Tx,
    /// Bundle pinned when the job started.
    pub config: std::sync::Arc<CompiledBundle>,
    /// Council levers from the KV cache, when a council has published them.
    pub city_levers: Option<CityLevers>,
    /// Game hour being simulated.
    pub hour: terra_core::domain::GameHour,
    /// Local civil time.
    pub local: LocalTime,
    /// City.
    pub city: CityFacts,
    /// Reality snapshot for the city's country.
    pub reality: std::sync::Arc<RealitySnapshot>,
    /// Weather at the city centre.
    pub weather: WeatherSample,
    /// Avatars present at the start of the hour, minus anyone who arrived elsewhere.
    pub avatars: Vec<AvatarRow>,
    /// Avatars who arrived in another city during `travel`.
    pub departed: Vec<AvatarRow>,
    /// Open businesses, plus workplaces avatars point at.
    pub businesses: Vec<BusinessRow>,
    /// Visit candidates: NPC places and player businesses.
    pub places: Vec<Place>,
    /// NPC POIs by category, excluding taken-over POIs.
    pub npc_competitors: HashMap<BusinessCategory, Vec<Competitor>>,
    /// Player-business customers counted by `routine_spending`.
    pub player_customers: HashMap<BusinessId, u32>,
    /// Avatar visits this hour, by business category. The business stage subtracts these from demand.
    pub avatar_visits: HashMap<BusinessCategory, u32>,
    /// Centi-coins players spent at each player business this hour.
    pub player_spend: HashMap<BusinessId, i64>,
    /// Plots with `holdings.frozen = true`.
    pub frozen_plots: HashSet<String>,
    /// Wallet balances in centi-coins, updated as stages add ledger lines.
    pub wallets: HashMap<AccountId, i64>,
    /// Familiarity loaded for the avatars in this job.
    pub familiarity: HashMap<AccountId, HashMap<String, VisitState>>,
    /// Passport stamps already held in this city.
    pub stamps: HashMap<AccountId, HashSet<String>>,
    /// Chosen daily option, keyed by `(account, slot)`.
    pub choices: HashMap<(AccountId, String), String>,
    /// Friendships touching these avatars.
    pub friendships: HashMap<(AccountId, AccountId), FriendState>,
    /// Home-plot centroids.
    pub home_centroids: HashMap<String, (f64, f64)>,
    /// Metrics accumulated by the stages.
    pub metrics: CityMetrics,
    /// Ledger lines not yet posted.
    pub ledger: LedgerBatch,
    /// Diary facts to append this hour.
    pub diary: Vec<(AccountId, Value)>,
    /// Notifications to insert and publish.
    pub notify: NotifyQueue,
    /// City events to publish after commit.
    pub events: Vec<CityEvent>,
    /// Accounts whose wallet changed.
    pub wallet_changed: HashSet<AccountId>,
    /// Items charged so far this hour, by kind and payer: the next item of the
    /// same kind and payer gets the next number in its idempotency key.
    pub charge_seq: HashMap<(LedgerKind, AccountId), u32>,
    /// Accounts whose `deposits.amount` must be re-synced from the ledger
    /// once this stage's interest has been posted.
    pub deposit_touched: Vec<AccountId>,
    /// Notifications that a `terra-db` lifecycle call already inserted. They
    /// are published after the commit but not inserted again.
    pub inserted_notices: Vec<InsertedNotice>,
    /// Set when the heartbeat lost the claim on this city-hour.
    pub claim_lost: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// NATS client. The civic stage publishes the city-lever KV from here.
    pub nats: Option<async_nats::Client>,
    /// World bucket. Stages that read objects use this.
    ///
    /// Stored as the concrete client: `ObjectStore` is not object-safe.
    pub s3: Option<std::sync::Arc<object_store::aws::AmazonS3>>,
}

/// What happened to one charged item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Charged {
    /// Posted: the coins moved.
    Paid,
    /// The payer's balance did not cover it. Nothing moved; apply the stage's
    /// failure branch.
    Declined,
    /// The post hit a lock timeout or a deadlock and was rolled back to its
    /// savepoint. Nothing moved. The caller decides whether to skip the item
    /// or retry the hour.
    Skipped,
}

impl CityCtx {
    /// Posts one obligation as its own ledger transaction.
    ///
    /// The post runs in a savepoint (`terra_db::ledger::post_ex`): on
    /// `insufficient_funds` it is rolled back, the wallet cache of every
    /// debited player is refreshed from the database, and the item is
    /// [`Charged::Declined`], so the stage applies its failure branch (the
    /// purchase is not made, the wage goes unpaid). The decision is the
    /// database's balance at this moment, inside this transaction, so it is
    /// the same on a retry of the same data. Never fails the hour for one payer.
    ///
    /// `extra` names the item inside `stage` and `kind` (see
    /// [`crate::idem::ledger_idem`]); the same key twice is a bug.
    ///
    /// # Errors
    ///
    /// Returns an error for an unbalanced item, a duplicate key, or any
    /// database failure other than an overdraft, a lock timeout or a deadlock.
    pub async fn charge(
        &mut self,
        stage: &str,
        kind: LedgerKind,
        extra: &str,
        lines: &[(LedgerAccount, Coins)],
    ) -> anyhow::Result<Charged> {
        let lines = crate::ledger::merged(lines)?;
        if lines.len() < 2 {
            return Ok(Charged::Paid);
        }
        let city = self.city.id.get();
        let hour = self.hour.start();
        let key = crate::ledger::item_key(stage, kind, city, hour, extra);
        match crate::store::post_tx(&mut self.tx, kind, key, hour, city, &lines).await {
            Ok(crate::store::Posted::Inserted) => {
                for (account, amount) in &lines {
                    if let LedgerAccount::Player(id) = account {
                        self.credit_wallet(*id, *amount);
                    }
                }
                Ok(Charged::Paid)
            }
            Ok(crate::store::Posted::Replayed) => {
                anyhow::bail!("duplicate {stage} {kind} charge key {extra}")
            }
            Err(terra_db::DbError::InsufficientFunds) => {
                metrics::counter!("terra_tick_charge_declined_total", "kind" => kind.as_str())
                    .increment(1);
                self.refresh_wallets(&lines).await?;
                Ok(Charged::Declined)
            }
            Err(terra_db::DbError::Conflict) => {
                metrics::counter!("terra_tick_item_conflict_total", "kind" => kind.as_str())
                    .increment(1);
                tracing::warn!(stage, kind = %kind, extra, "lock wait or deadlock on a charge; item not posted");
                Ok(Charged::Skipped)
            }
            Err(err) => Err(err.into()),
        }
    }

    /// The next number for an item of `kind` paid by `payer` this hour.
    pub fn next_charge_seq(&mut self, kind: LedgerKind, payer: AccountId) -> u32 {
        let entry = self.charge_seq.entry((kind, payer)).or_insert(0);
        let n = *entry;
        *entry += 1;
        n
    }

    /// Re-reads the wallet of every player in `lines` into the cache.
    async fn refresh_wallets(&mut self, lines: &[(LedgerAccount, Coins)]) -> anyhow::Result<()> {
        let players: Vec<LedgerAccount> = lines
            .iter()
            .filter(|(account, _)| matches!(account, LedgerAccount::Player(_)))
            .map(|(account, _)| *account)
            .collect();
        let balances = terra_db::ledger::balances(&mut self.tx, &players).await?;
        for (account, balance) in players.iter().zip(balances) {
            if let LedgerAccount::Player(id) = account {
                self.wallets.insert(*id, balance.centi());
            }
        }
        Ok(())
    }

    /// Whether `plot_id` is frozen. Stages skip that holding.
    #[must_use]
    pub fn holding_frozen(&self, plot_id: &str) -> bool {
        self.frozen_plots.contains(plot_id)
    }

    /// Queue a notification. The id is assigned here.
    pub fn push_notify(&mut self, account: AccountId, kind: &str, payload: Value) {
        self.notify.push(Notice {
            account,
            kind: kind.to_owned(),
            payload,
        });
    }

    /// Queue a diary fact for the local date.
    pub fn push_diary(&mut self, account: AccountId, fact: Value) {
        self.diary.push((account, fact));
    }

    /// Adjust the in-memory wallet and remember that it changed.
    pub fn credit_wallet(&mut self, account: AccountId, amount: Coins) {
        let entry = self.wallets.entry(account).or_insert(0);
        *entry = entry.saturating_add(amount.centi());
        self.wallet_changed.insert(account);
    }
}
