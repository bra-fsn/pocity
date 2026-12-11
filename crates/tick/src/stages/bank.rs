//! Deposit interest and mortgage collection.
//!
//! Interest is minted into `deposit:<id>` every hour. Mortgage instalments
//! run at local hour 00. A default backdates `arrears_since` so the next
//! local midnight enters bankruptcy.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Context;
use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use futures::future::BoxFuture;
use serde_json::{Value, json};
use terra_core::cel::CompiledBundle;
use terra_core::cel::Ctx;
use terra_core::domain::{
    AccountId, AuctionId, AuctionKind, AuctionStatus, BusinessCategory, BusinessId, BusinessStatus,
    CityId, Coins, HazardKind, Housing, LedgerAccount, LedgerKind, MortgageId, OpeningHours,
    PlotId, PlotStatus, PriceLevel, RentalId, RentalStatus,
};
use terra_core::reality::RealitySnapshot;
use uuid::Uuid;

use crate::ctx::{CityCtx, Stage, WeatherSample};

pub(crate) use crate::idem::TICK_NS;

/// Hourly interest, and mortgages at local midnight.
pub struct Bank;

/// Pipeline entry for this stage.
pub static STAGE: Bank = Bank;

impl Stage for Bank {
    fn name(&self) -> &'static str {
        "bank"
    }

    fn run<'a>(&'a self, ctx: &'a mut CityCtx) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move { run_stage(self.name(), ctx, apply).await })
    }
}

/// Savepoint a stage works under, so it can start over.
const STAGE_SAVEPOINT: &str = "tick_stage";
/// How often a stage may start over before the hour is retried instead.
const MAX_REPLAYS: u32 = 8;

/// Loads the stage's world, applies its rules and writes the result.
///
/// Money moves item by item. Each obligation (a rent, a tax, a mortgage
/// payment, a bid refund, ...) is one ledger transaction, posted after the
/// domain row it belongs to was written by compare-and-set (a row that changed
/// meanwhile is skipped, and so is its charge). The rules decide from the
/// balances read at the start of the stage, inside this transaction. When a
/// post finds the wallet short anyway (the player spent between the read and
/// the post), nothing is trimmed and nothing is forgiven: the stage is rolled
/// back to its savepoint and run again from freshly read balances, so the
/// failure branch of the rules (a missed rent day, a missed instalment,
/// tax arrears, a voided bid) applies to that item.
pub(crate) async fn run_stage(
    stage: &'static str,
    ctx: &mut CityCtx,
    apply: fn(&mut World) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    ctx.tx.savepoint(STAGE_SAVEPOINT).await?;
    let mark = ctx.tx.supply_mark();
    for attempt in 1..=MAX_REPLAYS {
        let mut world = load(ctx).await?;
        let loaded = world.clone();
        apply(&mut world)?;
        crate::race::fire(stage).await;
        match persist::save(ctx, &loaded, &world).await? {
            persist::Saved::Done(effects) => {
                ctx.tx.release_savepoint(STAGE_SAVEPOINT).await?;
                persist::apply_effects(ctx, &loaded, &world, &effects);
                return Ok(());
            }
            persist::Saved::Replay(why) => {
                ctx.tx.rollback_to_savepoint(STAGE_SAVEPOINT).await?;
                ctx.tx.supply_rewind(mark);
                metrics::counter!("terra_tick_stage_replays_total", "stage" => stage, "why" => why)
                    .increment(1);
                tracing::warn!(
                    stage,
                    attempt,
                    why,
                    "a wallet or row changed during the stage; running it again"
                );
            }
        }
    }
    anyhow::bail!("stage {stage} kept changing under it; the hour will be retried")
}

pub(crate) fn apply(world: &mut World) -> anyhow::Result<()> {
    if !world.begin("bank") {
        return Ok(());
    }
    pay_interest(world)?;
    if world.daily {
        pay_mortgages(world)?;
    }
    world.flush("bank")
}

fn pay_interest(world: &mut World) -> anyhow::Result<()> {
    let ids: Vec<AccountId> = world.deposits.keys().copied().collect();
    for id in ids {
        let Some(dep) = world.deposits.get(&id).cloned() else {
            continue;
        };
        let principal = world.balance(&LedgerAccount::Deposit(id));
        if principal <= 0 || dep.apr <= 0.0 {
            continue;
        }
        let interest = scale(principal, dep.apr / 8_760.0)?;
        if interest <= 0 {
            continue;
        }
        let extra = id.to_string();
        world.accrue(
            LedgerKind::DepositInterest,
            &extra,
            LedgerAccount::Mint,
            LedgerAccount::Deposit(id),
            interest,
        )?;
        let balance = world.balance(&LedgerAccount::Deposit(id));
        if let Some(row) = world.deposits.get_mut(&id) {
            row.amount = balance;
        }
    }
    Ok(())
}

fn pay_mortgages(world: &mut World) -> anyhow::Result<()> {
    let ids: Vec<MortgageId> = world.mortgages.keys().copied().collect();
    let grace = world.config.bundle().economy.bankruptcy.grace_days;
    let default_after = world
        .config
        .bundle()
        .bank
        .mortgage
        .default_after_missed_days;
    for id in ids {
        let Some(row) = world.mortgages.get(&id).cloned() else {
            continue;
        };
        if row.status != "active" || row.balance <= 0 {
            continue;
        }
        let extra = id.to_string();
        let interest_due = scale(row.balance, row.apr / 365.0)?;
        let due = row
            .payment_per_day
            .min(row.balance.saturating_add(interest_due));
        let owner = LedgerAccount::Player(row.account);
        if due > 0 && world.can_debit(&owner, due) {
            let interest = interest_due.min(due);
            let principal = due - interest;
            world.accrue(
                LedgerKind::MortgagePayment,
                &extra,
                owner,
                LedgerAccount::Burn,
                due,
            )?;
            if let Some(live) = world.mortgages.get_mut(&id) {
                live.balance = live.balance.saturating_sub(principal).max(0);
                live.missed_days = 0;
                if live.balance == 0 {
                    live.status = String::from("repaid");
                }
            }
        } else {
            let missed = row.missed_days.saturating_add(1);
            if let Some(live) = world.mortgages.get_mut(&id) {
                live.missed_days = missed;
            }
            world.notify(
                row.account,
                "mortgage_missed",
                json!({"mortgage_id": id.to_string(), "missed_days": missed}),
            );
            if u32::try_from(missed).unwrap_or(u32::MAX) >= default_after {
                if let Some(live) = world.mortgages.get_mut(&id) {
                    live.status = String::from("defaulted");
                }
                default_holding(world, &row.plot_id, grace)?;
            }
        }
    }
    Ok(())
}

/// Sets the arrears clock so the next local midnight, not this one, goes bankrupt.
fn default_holding(world: &mut World, plot: &PlotId, grace_days: u32) -> anyhow::Result<()> {
    let Some(holding) = world.holdings.get_mut(plot) else {
        return Ok(());
    };
    if holding.frozen {
        return Ok(());
    }
    let back = grace_days.saturating_sub(1);
    holding.arrears_since = Some(sub_days(world.hour, back)?);
    if holding.tax_arrears <= 0 {
        holding.tax_arrears = 1;
    }
    Ok(())
}

/// In-memory city for one tick hour. Stages mutate it in id order.
#[derive(Clone, Debug)]
pub(crate) struct World {
    pub city_id: CityId,
    pub hour: DateTime<Utc>,
    pub local_hour: u8,
    /// First game hour of the local date: the hour that runs the daily work.
    pub daily: bool,
    pub local_date: NaiveDate,
    pub population: f64,
    pub centre_lon: f64,
    pub centre_lat: f64,
    pub price_index: f64,
    pub wage_index: f64,
    pub property_tax_rate: f64,
    pub sales_tax_rate: f64,
    pub vacancy_rate: f64,
    pub budget_parks: f64,
    pub budget_roads: f64,
    pub budget_buses: f64,
    pub budget_effects: Value,
    pub config: std::sync::Arc<CompiledBundle>,
    pub reality: std::sync::Arc<RealitySnapshot>,
    pub weather: WeatherSample,
    /// Keyed by [`LedgerAccount`]'s text form. `LedgerAccount` is not `Ord`.
    pub balances: BTreeMap<String, i64>,
    pub businesses: BTreeMap<BusinessId, Biz>,
    pub npcs: BTreeMap<BusinessCategory, Vec<NpcComp>>,
    pub player_customers: BTreeMap<BusinessId, u32>,
    pub avatar_visits: BTreeMap<BusinessCategory, u32>,
    pub player_spend: BTreeMap<BusinessId, i64>,
    pub avatars: BTreeMap<AccountId, Avatar>,
    pub holdings: BTreeMap<PlotId, Holding>,
    pub rentals: BTreeMap<RentalId, Rental>,
    pub auctions: BTreeMap<AuctionId, Auction>,
    pub bids: Vec<Bid>,
    /// Bids deleted because the bidder's escrow no longer covers them.
    pub voided: Vec<(AuctionId, AccountId)>,
    pub mortgages: BTreeMap<MortgageId, Mortgage>,
    pub deposits: BTreeMap<AccountId, Deposit>,
    pub hazards: Vec<Hazard>,
    pub exposures: Vec<Exposure>,
    pub avatar_hazards: Vec<AvatarHazard>,
    pub diary_buf: Vec<Fact>,
    pub diary_days: BTreeMap<(AccountId, NaiveDate), Vec<Value>>,
    pub notifications: Vec<Note>,
    pub events: Vec<CityEv>,
    pub ledger: Vec<Posted>,
    pub hourly: Vec<HourRow>,
    pub metrics: Metrics,
    /// Holdings deleted this hour (returned to the NPC pool).
    pub removed: Vec<PlotId>,
    /// Fire-sale auctions opened this hour.
    pub opened: Vec<Auction>,
    pending: BTreeMap<(LedgerKind, String), Vec<(LedgerAccount, i64)>>,
    started: BTreeSet<String>,
    seen: BTreeSet<Uuid>,
}

/// One player business.
#[derive(Clone, Debug)]
pub(crate) struct Biz {
    pub id: BusinessId,
    pub plot_id: PlotId,
    pub owner: AccountId,
    pub category: BusinessCategory,
    pub price: PriceLevel,
    pub hours: OpeningHours,
    pub staff: i32,
    pub quality: f64,
    pub status: BusinessStatus,
    pub area_m2: f64,
    pub regulars: u32,
    pub last_hint_day: Option<NaiveDate>,
    pub lon: f64,
    pub lat: f64,
}

/// One NPC competitor. v1 distance is metres to the city centre.
#[derive(Clone, Debug)]
pub(crate) struct NpcComp {
    #[allow(dead_code, reason = "kept for the contract shape; not read yet")]
    pub id: String,
    pub capacity: f64,
    pub quality: f64,
    pub lon: f64,
    pub lat: f64,
}

/// Avatar fields the stages read.
#[derive(Clone, Debug)]
pub(crate) struct Avatar {
    pub id: AccountId,
    pub housing: Housing,
    pub home_plot: Option<PlotId>,
    pub workplace: Option<BusinessId>,
    pub food: f32,
    pub rest: f32,
    pub fun: f32,
}

/// Owned or bankrupt plot. `value_centi` is the tax base.
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct Holding {
    pub plot_id: PlotId,
    pub owner: Option<AccountId>,
    pub status: PlotStatus,
    pub condition: f64,
    pub damage: f64,
    pub insured: bool,
    pub frozen: bool,
    pub tax_arrears: i64,
    pub arrears_since: Option<DateTime<Utc>>,
    pub bankrupt_since: Option<DateTime<Utc>>,
    pub fire_sale_price: Option<i64>,
    pub value_centi: i64,
}

/// One rental unit.
#[derive(Clone, Debug)]
pub(crate) struct Rental {
    pub id: RentalId,
    pub plot_id: PlotId,
    pub landlord: Option<AccountId>,
    pub tenant: Option<AccountId>,
    pub tenant_npc: bool,
    pub rent_per_day: i64,
    pub market_rent: i64,
    pub status: RentalStatus,
    pub failed_days: i32,
    pub started_on: Option<NaiveDate>,
}

/// Open or settled auction. v1 only settles `fire_sale`.
#[derive(Clone, Debug)]
pub(crate) struct Auction {
    pub id: AuctionId,
    pub plot_id: PlotId,
    pub kind: AuctionKind,
    pub min_bid: i64,
    pub ends_at: DateTime<Utc>,
    pub status: AuctionStatus,
    pub winner: Option<AccountId>,
    pub winning_bid: Option<i64>,
}

/// Escrowed bid.
#[derive(Clone, Debug)]
pub(crate) struct Bid {
    pub auction: AuctionId,
    pub bidder: AccountId,
    pub amount: i64,
    pub placed_at: DateTime<Utc>,
}

/// Active loan.
#[derive(Clone, Debug)]
pub(crate) struct Mortgage {
    pub id: MortgageId,
    pub account: AccountId,
    pub plot_id: PlotId,
    pub balance: i64,
    pub apr: f64,
    pub payment_per_day: i64,
    pub status: String,
    pub missed_days: i32,
}

/// Bank deposit. `amount` mirrors the `deposit:` ledger balance.
#[derive(Clone, Debug)]
pub(crate) struct Deposit {
    pub account: AccountId,
    pub amount: i64,
    pub apr: f64,
}

/// Hazard not yet applied in this city.
#[derive(Clone, Debug)]
pub(crate) struct Hazard {
    pub event_id: String,
    pub kind: HazardKind,
    pub severity: f64,
    pub processed: bool,
}

/// Player holding or player-business plot inside a hazard footprint.
///
/// NPC plots are omitted in v1: their values are computed, and a damage
/// factor would have to live in a per-event table the tick does not store.
#[derive(Clone, Debug)]
pub(crate) struct Exposure {
    pub event_id: String,
    pub plot_id: PlotId,
    pub distance_km: f64,
}

/// Avatar standing in a hazard footprint.
#[derive(Clone, Debug)]
pub(crate) struct AvatarHazard {
    pub event_id: String,
    pub account: AccountId,
}

/// Diary fact buffered this hour.
#[derive(Clone, Debug)]
pub(crate) struct Fact {
    pub account: AccountId,
    pub body: Value,
}

/// Notification queued for the player.
#[derive(Clone, Debug)]
pub(crate) struct Note {
    pub account: AccountId,
    pub kind: String,
    pub payload: Value,
}

/// City event queued for the hour.
#[derive(Clone, Debug)]
pub(crate) struct CityEv {
    pub kind: String,
    pub plot_id: Option<String>,
    pub business_id: Option<String>,
    pub data: Value,
}

/// One aggregated ledger transaction.
#[derive(Clone, Debug)]
pub(crate) struct Posted {
    #[cfg_attr(not(test), allow(dead_code, reason = "used by tests; wired in later"))]
    pub key: Uuid,
    /// Stage that posted it; part of the idempotency key.
    pub stage: String,
    pub kind: LedgerKind,
    pub extra: String,
    pub lines: Vec<(LedgerAccount, i64)>,
}

/// `business_hourly` row.
#[derive(Clone, Debug)]
pub(crate) struct HourRow {
    pub business: BusinessId,
    pub hour: DateTime<Utc>,
    pub customers: i32,
    pub revenue: i64,
    pub costs: i64,
}

/// City-hour counters this stage set. Other counters stay on `CityCtx`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Metrics {
    pub business_count: i64,
    pub business_profit_total: i64,
    pub npc_spend_at_players: i64,
    pub rent_paid: i64,
    pub taxes_collected: i64,
    pub upkeep: i64,
    pub repairs: i64,
    pub listings: i64,
    pub auctions_open: i64,
    pub vacancy_rate: f64,
    pub bankrupt_plots: i64,
}

impl World {
    /// Empty city at `hour`, with config defaults for tax and vacancy.
    #[cfg_attr(not(test), allow(dead_code, reason = "used by tests; wired in later"))]
    pub(crate) fn blank(
        config: std::sync::Arc<CompiledBundle>,
        reality: std::sync::Arc<RealitySnapshot>,
        city_id: CityId,
        hour: DateTime<Utc>,
        local_hour: u8,
        local_date: NaiveDate,
    ) -> Self {
        let bundle = config.bundle();
        Self {
            city_id,
            hour,
            local_hour,
            daily: local_hour == 0,
            local_date,
            population: 2_000.0,
            centre_lon: 19.04,
            centre_lat: 47.50,
            price_index: 1.0,
            wage_index: 1.0,
            property_tax_rate: bundle.economy.default_taxes.property_rate_per_year,
            sales_tax_rate: bundle.economy.default_taxes.sales_rate,
            vacancy_rate: bundle.housing.vacancy.base_rate,
            budget_parks: 0.3,
            budget_roads: 0.4,
            budget_buses: 0.3,
            budget_effects: Value::Object(serde_json::Map::new()),
            config,
            reality,
            weather: WeatherSample::clear(),
            balances: BTreeMap::new(),
            businesses: BTreeMap::new(),
            npcs: BTreeMap::new(),
            player_customers: BTreeMap::new(),
            avatar_visits: BTreeMap::new(),
            player_spend: BTreeMap::new(),
            avatars: BTreeMap::new(),
            holdings: BTreeMap::new(),
            rentals: BTreeMap::new(),
            auctions: BTreeMap::new(),
            bids: Vec::new(),
            voided: Vec::new(),
            mortgages: BTreeMap::new(),
            deposits: BTreeMap::new(),
            hazards: Vec::new(),
            exposures: Vec::new(),
            avatar_hazards: Vec::new(),
            diary_buf: Vec::new(),
            diary_days: BTreeMap::new(),
            notifications: Vec::new(),
            events: Vec::new(),
            ledger: Vec::new(),
            hourly: Vec::new(),
            metrics: Metrics::default(),
            removed: Vec::new(),
            opened: Vec::new(),
            pending: BTreeMap::new(),
            started: BTreeSet::new(),
            seen: BTreeSet::new(),
        }
    }

    /// Opening balance. The matching coins are debited from `system:mint`.
    #[cfg_attr(not(test), allow(dead_code, reason = "used by tests; wired in later"))]
    pub(crate) fn mint_setup(&mut self, account: LedgerAccount, amount: i64) {
        if amount == 0 {
            return;
        }
        *self.balances.entry(account.to_string()).or_default() += amount;
        *self
            .balances
            .entry(LedgerAccount::Mint.to_string())
            .or_default() -= amount;
    }

    pub(crate) fn balance(&self, account: &LedgerAccount) -> i64 {
        self.balances
            .get(&account.to_string())
            .copied()
            .unwrap_or(0)
    }

    pub(crate) fn can_debit(&self, account: &LedgerAccount, amount: i64) -> bool {
        if amount <= 0 {
            return true;
        }
        match account {
            LedgerAccount::Player(_)
            | LedgerAccount::Escrow(_)
            | LedgerAccount::Deposit(_)
            | LedgerAccount::Treasury(_) => self.balance(account) >= amount,
            LedgerAccount::Mint | LedgerAccount::Burn => true,
        }
    }

    /// Second entry for the same stage and hour is a no-op.
    pub(crate) fn begin(&mut self, stage: &str) -> bool {
        self.started
            .insert(format!("{stage}:{}", self.hour.to_rfc3339()))
    }

    /// Moves `amount` and buffers the pair. `extra` splits the idempotency key.
    pub(crate) fn accrue(
        &mut self,
        kind: LedgerKind,
        extra: &str,
        from: LedgerAccount,
        to: LedgerAccount,
        amount: i64,
    ) -> anyhow::Result<()> {
        if amount <= 0 {
            return Ok(());
        }
        if !self.can_debit(&from, amount) {
            anyhow::bail!("insufficient funds");
        }
        self.bump(&from, -amount)?;
        self.bump(&to, amount)?;
        let bucket = self.pending.entry((kind, extra.to_owned())).or_default();
        bucket.push((from, -amount));
        bucket.push((to, amount));
        Ok(())
    }

    /// Pays up to `amount` from a player. Returns the unpaid remainder.
    pub(crate) fn pay_partial(
        &mut self,
        kind: LedgerKind,
        extra: &str,
        from: LedgerAccount,
        to: LedgerAccount,
        amount: i64,
    ) -> anyhow::Result<i64> {
        if amount <= 0 {
            return Ok(0);
        }
        let paid = amount.min(self.balance(&from).max(0));
        if paid > 0 {
            self.accrue(kind, extra, from, to, paid)?;
        }
        Ok(amount - paid)
    }

    pub(crate) fn flush(&mut self, stage: &str) -> anyhow::Result<()> {
        let pending = std::mem::take(&mut self.pending);
        for ((kind, extra), lines) in pending {
            let key = idem_key(stage, kind, self.city_id, self.hour, &extra);
            if !self.seen.insert(key) {
                continue;
            }
            let mut net: BTreeMap<String, (LedgerAccount, i64)> = BTreeMap::new();
            for (account, amount) in lines {
                let entry = net.entry(account.to_string()).or_insert((account, 0));
                entry.1 = entry.1.checked_add(amount).context("ledger overflow")?;
            }
            net.retain(|_, (_, amount)| *amount != 0);
            let sum = net
                .values()
                .try_fold(0i64, |acc, (_, amount)| acc.checked_add(*amount))
                .context("ledger overflow")?;
            if sum != 0 {
                anyhow::bail!("unbalanced ledger transaction");
            }
            if net.is_empty() {
                continue;
            }
            self.ledger.push(Posted {
                key,
                stage: stage.to_owned(),
                kind,
                extra,
                lines: net.into_values().collect(),
            });
        }
        Ok(())
    }

    pub(crate) fn notify(&mut self, account: AccountId, kind: &str, payload: Value) {
        self.notifications.push(Note {
            account,
            kind: kind.to_owned(),
            payload,
        });
    }

    pub(crate) fn fact(&mut self, account: AccountId, body: Value) {
        self.diary_buf.push(Fact { account, body });
    }

    pub(crate) fn event(
        &mut self,
        kind: &str,
        plot_id: Option<String>,
        business_id: Option<String>,
        data: Value,
    ) {
        self.events.push(CityEv {
            kind: kind.to_owned(),
            plot_id,
            business_id,
            data,
        });
    }

    /// Sum of every balance, including mint and burn. Balanced books stay at 0.
    #[cfg_attr(not(test), allow(dead_code, reason = "used by tests; wired in later"))]
    pub(crate) fn balance_sum(&self) -> anyhow::Result<i64> {
        self.balances
            .values()
            .try_fold(0i64, |acc, amount| acc.checked_add(*amount))
            .context("balance sum overflow")
    }

    /// Coin supply: `-mint - burn`.
    #[cfg_attr(not(test), allow(dead_code, reason = "used by tests; wired in later"))]
    pub(crate) fn supply(&self) -> anyhow::Result<i64> {
        let mint = self.balance(&LedgerAccount::Mint);
        let burn = self.balance(&LedgerAccount::Burn);
        mint.checked_neg()
            .and_then(|value| value.checked_sub(burn))
            .context("supply overflow")
    }

    #[cfg_attr(not(test), allow(dead_code, reason = "used by tests; wired in later"))]
    pub(crate) fn volume(&self, kind: LedgerKind) -> i64 {
        self.ledger
            .iter()
            .filter(|tx| tx.kind == kind)
            .map(|tx| {
                tx.lines
                    .iter()
                    .filter(|(_, amount)| *amount > 0)
                    .map(|(_, amount)| *amount)
                    .sum::<i64>()
            })
            .sum()
    }

    #[cfg_attr(not(test), allow(dead_code, reason = "used by tests; wired in later"))]
    pub(crate) fn advance_hour(&mut self) -> anyhow::Result<()> {
        self.hour = self
            .hour
            .checked_add_signed(TimeDelta::hours(1))
            .context("next hour")?;
        self.daily = self.local_hour == 23;
        if self.local_hour == 23 {
            self.local_hour = 0;
            self.local_date = self.local_date.succ_opt().context("next date")?;
        } else {
            self.local_hour += 1;
        }
        self.player_customers.clear();
        self.avatar_visits.clear();
        self.player_spend.clear();
        Ok(())
    }

    fn bump(&mut self, account: &LedgerAccount, delta: i64) -> anyhow::Result<()> {
        let next = self
            .balance(account)
            .checked_add(delta)
            .context("balance overflow")?;
        if matches!(
            account,
            LedgerAccount::Player(_) | LedgerAccount::Escrow(_) | LedgerAccount::Deposit(_)
        ) && next < 0
        {
            anyhow::bail!("insufficient funds");
        }
        self.balances.insert(account.to_string(), next);
        Ok(())
    }
}

pub(crate) fn idem_key(
    stage: &str,
    kind: LedgerKind,
    city: CityId,
    hour: DateTime<Utc>,
    extra: &str,
) -> Uuid {
    crate::idem::ledger_idem(stage, kind.as_str(), city.get(), hour, extra)
}

pub(crate) fn scale(centi: i64, factor: f64) -> anyhow::Result<i64> {
    if centi == 0 || factor == 0.0 {
        return Ok(0);
    }
    Ok(Coins::from_centi(centi).checked_mul_f64(factor)?.centi())
}

pub(crate) fn coins_of(coins: f64) -> anyhow::Result<i64> {
    Ok(Coins::from_coins_f64(coins)?.centi())
}

pub(crate) fn add_days(ts: DateTime<Utc>, days: u32) -> anyhow::Result<DateTime<Utc>> {
    let span = TimeDelta::try_days(i64::from(days)).context("day span")?;
    ts.checked_add_signed(span).context("date overflow")
}

pub(crate) fn sub_days(ts: DateTime<Utc>, days: u32) -> anyhow::Result<DateTime<Utc>> {
    let span = TimeDelta::try_days(i64::from(days)).context("day span")?;
    ts.checked_sub_signed(span).context("date overflow")
}

pub(crate) fn hour_end(hour: DateTime<Utc>) -> anyhow::Result<DateTime<Utc>> {
    hour.checked_add_signed(TimeDelta::hours(1))
        .context("hour end")
}

/// Unit interval in `[0, 1)` from a stable seed.
pub(crate) fn unit_hash(parts: &[&str]) -> f64 {
    let mut hasher = blake3::Hasher::new();
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            hasher.update(&[0xff]);
        }
        hasher.update(part.as_bytes());
    }
    let hash = hasher.finalize();
    let mut buf = [0u8; 8];
    buf.copy_from_slice(&hash.as_bytes()[..8]);
    let mantissa = u64::from_le_bytes(buf) >> 11;
    #[allow(clippy::cast_precision_loss)]
    {
        (mantissa as f64) / 9_007_199_254_740_992.0_f64
    }
}

pub(crate) fn stay_days(rental_id: &str) -> i64 {
    let hash = blake3::hash(format!("stay:{rental_id}").as_bytes());
    let mut buf = [0u8; 4];
    buf.copy_from_slice(&hash.as_bytes()[..4]);
    let n = u32::from_le_bytes(buf);
    i64::from(30 + (n % 151))
}

pub(crate) fn round_i32(value: f64) -> i32 {
    if !value.is_finite() || value <= 0.0 {
        return 0;
    }
    let rounded = value.round();
    if rounded >= f64::from(i32::MAX) {
        return i32::MAX;
    }
    #[allow(clippy::cast_possible_truncation)]
    {
        rounded as i32
    }
}

pub(crate) fn widen_i64(value: i64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    {
        value as f64
    }
}

/// Metres between two lon/lat points.
pub(crate) fn distance_m(lon1: f64, lat1: f64, lon2: f64, lat2: f64) -> f64 {
    const EARTH_M: f64 = 6_371_000.0;
    let p1 = lat1.to_radians();
    let p2 = lat2.to_radians();
    let dp = (lat2 - lat1).to_radians();
    let dl = (lon2 - lon1).to_radians();
    let h = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * EARTH_M * h.sqrt().asin()
}

pub(crate) fn eval_num(formula: &terra_core::cel::Formula, ctx: &Ctx) -> anyhow::Result<f64> {
    formula.eval_f64(ctx).context("formula")
}

pub(crate) fn price_mult(world: &World, level: PriceLevel) -> f64 {
    let levels = &world.config.bundle().businesses.price_levels;
    match level {
        PriceLevel::Budget => levels.budget,
        PriceLevel::Standard => levels.standard,
        PriceLevel::Premium => levels.premium,
    }
}

pub(crate) fn is_open(world: &World, hours: OpeningHours, local_hour: u8) -> bool {
    let windows = &world.config.bundle().businesses.hours;
    let window = match hours {
        OpeningHours::Day => windows.day,
        OpeningHours::Evening => windows.evening,
        OpeningHours::Late => windows.late,
    };
    let start = window.start();
    let end = window.end();
    match start.cmp(&end) {
        std::cmp::Ordering::Less => local_hour >= start && local_hour < end,
        std::cmp::Ordering::Greater => local_hour >= start || local_hour < end,
        std::cmp::Ordering::Equal => false,
    }
}

async fn load(ctx: &mut CityCtx) -> anyhow::Result<World> {
    persist::load(ctx).await
}

/// Database adapter. All SQL is in `terra_db::tick_world`.
///
/// Reads build the [`World`] once per stage attempt. Writes compare the world
/// after the stage with a copy taken before it and send only the differences,
/// as deltas or compare-and-set (see `terra_db::ticks`), so rows the api
/// changed during the hour are not overwritten. The ledger items of the stage
/// are posted here, one transaction each, after the row they hang on (a rent
/// after its rental, a mortgage payment after its mortgage, tax and upkeep
/// after their holding): a row whose compare-and-set skipped drops its
/// charges. A fire sale is settled in this order: lock the winner's bid, post
/// the sale, post the refunds, then `terra_db::lifecycle::settle_fire_sale_transfer`.
/// A demolition goes through `release_plot`. Market value is `acquired_price`.
/// Business floor area is the holding polygon's geodesic area. Rental
/// `market_rent` is the asked rent. NPC competitor area is unknown, so each
/// POI gets capacity 1 and the configured NPC quality. Avatar visits are
/// counted from this hour's diary facts.
#[allow(clippy::too_many_lines)]
mod persist {
    use std::collections::{BTreeMap, BTreeSet};
    use std::str::FromStr;

    use anyhow::Context;
    use chrono::{DateTime, NaiveDate, TimeZone, Utc};
    use serde_json::Value;
    use terra_core::domain::{
        AccountId, AuctionId, AuctionKind, AuctionStatus, BusinessCategory, BusinessId,
        BusinessStatus, CityId, Coins, LedgerAccount, LedgerKind, MortgageId, OpeningHours, PlotId,
        PlotStatus, PriceLevel, RentalId, RentalStatus,
    };
    use terra_db::lifecycle::{self, MortgageTreatment, ReleaseOptions};
    use terra_db::tick_world as tw;
    use uuid::Uuid;

    use super::{
        Auction, Avatar, AvatarHazard, Bid, Biz, Deposit, Exposure, Fact, Hazard, Holding,
        Mortgage, NpcComp, Posted, Rental, World,
    };
    use crate::ctx::{CityCtx, InsertedNotice};

    pub(super) async fn load(ctx: &mut CityCtx) -> anyhow::Result<World> {
        let hour = ctx.hour.start();
        let city = ctx.city.id;
        let (budget_value, budget_effects) = tw::city_budget(&mut ctx.tx, city)
            .await
            .context("load city budget")?;
        let mut world = World {
            city_id: city,
            hour,
            local_hour: ctx.local.hour,
            daily: ctx.local.daily,
            local_date: ctx.local.date,
            population: ctx.city.population,
            centre_lon: ctx.city.lon,
            centre_lat: ctx.city.lat,
            price_index: ctx.city.price_index,
            wage_index: ctx.city.wage_index,
            property_tax_rate: ctx.city.property_tax_rate,
            sales_tax_rate: ctx.city.sales_tax_rate,
            vacancy_rate: ctx.city.vacancy_rate,
            budget_parks: share(&budget_value, "parks"),
            budget_roads: share(&budget_value, "roads"),
            budget_buses: share(&budget_value, "buses"),
            budget_effects,
            config: ctx.config.clone(),
            reality: ctx.reality.clone(),
            weather: ctx.weather,
            balances: BTreeMap::new(),
            businesses: BTreeMap::new(),
            npcs: BTreeMap::new(),
            player_customers: ctx.player_customers.iter().map(|(k, v)| (*k, *v)).collect(),
            avatar_visits: BTreeMap::new(),
            player_spend: BTreeMap::new(),
            avatars: BTreeMap::new(),
            holdings: BTreeMap::new(),
            rentals: BTreeMap::new(),
            auctions: BTreeMap::new(),
            bids: Vec::new(),
            voided: Vec::new(),
            mortgages: BTreeMap::new(),
            deposits: BTreeMap::new(),
            hazards: Vec::new(),
            exposures: Vec::new(),
            avatar_hazards: Vec::new(),
            diary_buf: Vec::new(),
            diary_days: BTreeMap::new(),
            notifications: Vec::new(),
            events: Vec::new(),
            ledger: Vec::new(),
            hourly: Vec::new(),
            removed: Vec::new(),
            opened: Vec::new(),
            metrics: super::Metrics {
                business_count: ctx.metrics.business_count,
                business_profit_total: ctx.metrics.business_profit_total,
                npc_spend_at_players: ctx.metrics.npc_spend_at_players,
                rent_paid: ctx.metrics.rent_paid,
                taxes_collected: ctx.metrics.taxes_collected,
                upkeep: ctx.metrics.upkeep,
                repairs: ctx.metrics.repairs,
                listings: ctx.metrics.listings,
                auctions_open: ctx.metrics.auctions_open,
                vacancy_rate: ctx.metrics.vacancy_rate,
                bankrupt_plots: ctx.metrics.bankrupt_plots,
            },
            pending: BTreeMap::new(),
            started: std::collections::BTreeSet::new(),
            seen: std::collections::BTreeSet::new(),
        };
        for row in &ctx.avatars {
            world.avatars.insert(
                row.account_id,
                Avatar {
                    id: row.account_id,
                    housing: row.housing,
                    home_plot: row
                        .home_plot_id
                        .as_deref()
                        .and_then(|id| PlotId::new(id).ok()),
                    workplace: row.workplace_business_id,
                    food: row.needs.food,
                    rest: row.needs.rest,
                    fun: row.needs.fun,
                },
            );
        }
        let npc_quality = ctx.config.bundle().businesses.npc_filler.npc_quality;
        for (category, comps) in &ctx.npc_competitors {
            let list = comps
                .iter()
                .map(|comp| NpcComp {
                    id: comp.place_id.clone(),
                    capacity: 1.0,
                    quality: npc_quality,
                    lon: comp.lon,
                    lat: comp.lat,
                })
                .collect();
            world.npcs.insert(*category, list);
        }
        load_holdings(&mut world, ctx).await?;
        load_businesses(&mut world, ctx).await?;
        absorb_diary(&mut world, &ctx.diary);
        load_rentals(&mut world, ctx).await?;
        load_auctions(&mut world, ctx).await?;
        load_mortgages(&mut world, ctx).await?;
        load_deposits(&mut world, ctx).await?;
        load_hazards(&mut world, ctx).await?;
        load_diary_days(&mut world, ctx).await?;
        load_balances(&mut world, ctx).await?;
        Ok(world)
    }

    /// What [`save`] did.
    pub(super) enum Saved {
        /// Every write and post went through. The effects are for the context.
        Done(Effects),
        /// Something changed under the stage (a wallet no longer covers an
        /// item, a bid vanished). The caller rolls the stage back and runs it
        /// again from fresh reads. The string is the metric label.
        Replay(&'static str),
    }

    /// What the database writes of one stage hand to the context.
    #[derive(Default)]
    pub(super) struct Effects {
        notices: Vec<lifecycle::Notice>,
        /// Lines of the ledger items that were inserted.
        posted: Vec<Vec<(LedgerAccount, i64)>>,
    }

    /// The row a charge hangs on. When the compare-and-set write of that row
    /// skips (the row changed meanwhile), its charges are not posted.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    enum Anchor {
        Rental(RentalId),
        Mortgage(MortgageId),
        Holding(PlotId),
        Auction(AuctionId),
    }

    fn anchor_of(item: &Posted) -> Option<Anchor> {
        let plot_of = |extra: &str| {
            let text = extra.strip_prefix("arrears:").unwrap_or(extra);
            PlotId::new(text).ok().map(Anchor::Holding)
        };
        match item.kind {
            LedgerKind::Rent => item.extra.parse().ok().map(Anchor::Rental),
            LedgerKind::MortgagePayment => item.extra.parse().ok().map(Anchor::Mortgage),
            LedgerKind::PropertyTax | LedgerKind::Upkeep | LedgerKind::InsurancePremium => {
                plot_of(&item.extra)
            }
            LedgerKind::FireSale if item.stage == "bankruptcy" => plot_of(&item.extra),
            LedgerKind::FireSale => item.extra.parse().ok().map(Anchor::Auction),
            LedgerKind::BidRefund => item
                .extra
                .split(':')
                .next()
                .and_then(|id| id.parse().ok())
                .map(Anchor::Auction),
            _ => None,
        }
    }

    /// Writes what the stage changed. `loaded` is the world before `apply`.
    ///
    /// Order: domain rows first (compare-and-set, so the locks a charge needs
    /// on holdings, rentals and mortgages come before its balance locks), then
    /// the fire-sale settlements (winner's bid locked, payment posted, plot
    /// transferred), then every remaining ledger item, one transaction each,
    /// skipping the items whose row did not match.
    #[allow(clippy::too_many_lines)]
    pub(super) async fn save(
        ctx: &mut CityCtx,
        loaded: &World,
        world: &World,
    ) -> anyhow::Result<Saved> {
        let mut effects = Effects::default();
        let city = world.city_id;
        let anchored: BTreeSet<Anchor> = world.ledger.iter().filter_map(anchor_of).collect();
        let mut failed: BTreeSet<Anchor> = BTreeSet::new();
        let settled: Vec<&Auction> = world
            .auctions
            .values()
            .filter(|auction| {
                auction.status == AuctionStatus::Settled
                    && loaded
                        .auctions
                        .get(&auction.id)
                        .is_some_and(|before| before.status == AuctionStatus::Open)
            })
            .collect();
        let settled_plots: Vec<&PlotId> = settled.iter().map(|auction| &auction.plot_id).collect();

        for (auction, bidder) in &world.voided {
            tw::void_bid(&mut ctx.tx, *auction, *bidder)
                .await
                .context("void bid")?;
        }
        for holding in world.holdings.values() {
            if settled_plots.contains(&&holding.plot_id) {
                continue;
            }
            let Some(before) = loaded.holdings.get(&holding.plot_id) else {
                continue;
            };
            let mut change = holding_change(before, holding);
            change.verify = anchored.contains(&Anchor::Holding(holding.plot_id.clone()));
            if !change.verify && !holding_differs(&change) {
                continue;
            }
            if !tw::write_holding_change(&mut ctx.tx, &change)
                .await
                .context("save holding")?
            {
                skipped("holding");
                failed.insert(Anchor::Holding(holding.plot_id.clone()));
            }
        }
        for plot in &world.removed {
            let opts = ReleaseOptions {
                at: world.hour,
                force_frozen: false,
                mortgages: MortgageTreatment::Settle,
                reason: "bankruptcy",
                notify_owner: false,
            };
            match lifecycle::release_plot(&mut ctx.tx, plot, &opts).await {
                Ok(released) => effects.notices.extend(released.footprint.notices),
                Err(terra_db::DbError::NotFound) => {
                    skipped("release");
                    failed.insert(Anchor::Holding(plot.clone()));
                }
                Err(err) => return Err(err).context("release plot"),
            }
        }
        for biz in world.businesses.values() {
            let Some(before) = loaded.businesses.get(&biz.id) else {
                continue;
            };
            let change = tw::BusinessChange {
                business_id: biz.id,
                quality_delta: biz.quality - before.quality,
                status: (before.status != biz.status).then(|| {
                    (
                        before.status.as_str().to_owned(),
                        biz.status.as_str().to_owned(),
                    )
                }),
                last_hint_day: (before.last_hint_day != biz.last_hint_day)
                    .then_some(biz.last_hint_day),
            };
            if change.quality_delta == 0.0
                && change.status.is_none()
                && change.last_hint_day.is_none()
            {
                continue;
            }
            if !tw::write_business_change(&mut ctx.tx, &change)
                .await
                .context("save business")?
            {
                skipped("business");
            }
        }
        for row in &world.hourly {
            tw::upsert_business_hour(
                &mut ctx.tx,
                row.business,
                row.hour,
                row.customers,
                row.revenue,
                row.costs,
            )
            .await
            .context("save business hour")?;
        }
        for rental in world.rentals.values() {
            let Some(before) = loaded.rentals.get(&rental.id) else {
                continue;
            };
            let unchanged = rental.tenant == before.tenant
                && rental.tenant_npc == before.tenant_npc
                && rental.status == before.status
                && rental.failed_days == before.failed_days
                && rental.started_on == before.started_on;
            if unchanged && !anchored.contains(&Anchor::Rental(rental.id)) {
                continue;
            }
            // Unchanged but charged: write the row as it is. The statement is
            // the compare-and-set that says the tenant still holds the unit.
            let change = tw::RentalChange {
                rental_id: rental.id,
                status_before: before.status.as_str().to_owned(),
                tenant_before: before.tenant,
                tenant: rental.tenant,
                tenant_npc: rental.tenant_npc,
                status: rental.status.as_str().to_owned(),
                failed_days: i16_of(rental.failed_days),
                started_at: rental.started_on.and_then(utc_midnight),
                hour: world.hour,
            };
            if !tw::write_rental_change(&mut ctx.tx, &change)
                .await
                .context("save rental")?
            {
                skipped("rental");
                failed.insert(Anchor::Rental(rental.id));
            }
        }
        for mortgage in world.mortgages.values() {
            let Some(before) = loaded.mortgages.get(&mortgage.id) else {
                continue;
            };
            let unchanged = mortgage.balance == before.balance
                && mortgage.missed_days == before.missed_days
                && mortgage.status == before.status;
            if unchanged && !anchored.contains(&Anchor::Mortgage(mortgage.id)) {
                continue;
            }
            let change = tw::MortgageChange {
                mortgage_id: mortgage.id,
                status_before: before.status.clone(),
                balance_delta: mortgage.balance - before.balance,
                missed_days: i16_of(mortgage.missed_days),
                status: mortgage.status.clone(),
            };
            if !tw::write_mortgage_change(&mut ctx.tx, &change)
                .await
                .context("save mortgage")?
            {
                skipped("mortgage");
                failed.insert(Anchor::Mortgage(mortgage.id));
            }
        }
        for auction in &world.opened {
            tw::open_auction(
                &mut ctx.tx,
                auction.id,
                auction.plot_id.as_str(),
                city,
                auction.kind.as_str(),
                auction.min_bid,
                world.hour,
                auction.ends_at,
            )
            .await
            .context("open auction")?;
        }
        for auction in world.auctions.values() {
            let Some(before) = loaded.auctions.get(&auction.id) else {
                continue;
            };
            if before.status == AuctionStatus::Open && auction.status == AuctionStatus::Cancelled {
                let closed = tw::cancel_auction_row(&mut ctx.tx, auction.id)
                    .await
                    .context("cancel auction")?;
                if !closed {
                    skipped("auction");
                    failed.insert(Anchor::Auction(auction.id));
                }
            }
        }
        if world.vacancy_rate.to_bits() != loaded.vacancy_rate.to_bits()
            || world.budget_effects != loaded.budget_effects
        {
            tw::write_city_effects(&mut ctx.tx, city, world.vacancy_rate, &world.budget_effects)
                .await
                .context("save city state")?;
        }
        for hazard in &world.hazards {
            if hazard.processed {
                tw::mark_hazard_applied(&mut ctx.tx, &hazard.event_id, city)
                    .await
                    .context("mark hazard")?;
            }
        }
        if world.local_hour == 22 {
            for ((account, day), facts) in &world.diary_days {
                if *day != world.local_date {
                    continue;
                }
                tw::replace_diary_day(&mut ctx.tx, *account, *day, facts)
                    .await
                    .context("write diary day")?;
            }
        }

        let mut done: BTreeSet<usize> = BTreeSet::new();
        for auction in &settled {
            let Some(winner) = auction.winner else {
                continue;
            };
            // The winner's bid must still exist, with the amount the stage
            // decided on: the row lock keeps it there until the transfer. A
            // bidder who started over (bid dropped, escrow burned) is not the
            // winner any more; the next run picks the next bid.
            let price = auction.winning_bid.unwrap_or(0);
            match tw::lock_bid(&mut ctx.tx, auction.id, winner)
                .await
                .context("lock winning bid")?
            {
                Some(amount) if amount == price => {}
                _ => return Ok(Saved::Replay("bid_gone")),
            }
            let anchor = Anchor::Auction(auction.id);
            // The sale first, in full or not at all, then the refunds, then the
            // plot: it never changes hands unpaid.
            for (index, item) in world.ledger.iter().enumerate() {
                if anchor_of(item).as_ref() != Some(&anchor) || item.kind != LedgerKind::FireSale {
                    continue;
                }
                done.insert(index);
                match post_item(ctx, world, item, &mut effects).await? {
                    Item::Short => return Ok(Saved::Replay("sale_short")),
                    Item::Posted | Item::Replayed => {}
                }
            }
            for (index, item) in world.ledger.iter().enumerate() {
                if anchor_of(item).as_ref() != Some(&anchor) || item.kind != LedgerKind::BidRefund {
                    continue;
                }
                done.insert(index);
                match post_item(ctx, world, item, &mut effects).await? {
                    Item::Short => return Ok(Saved::Replay("refund_short")),
                    Item::Posted | Item::Replayed => {}
                }
            }
            match lifecycle::settle_fire_sale_transfer(
                &mut ctx.tx,
                &auction.plot_id,
                winner,
                auction.id,
                Coins::from_centi(price),
                world.hour,
            )
            .await
            {
                Ok(transferred) => effects.notices.extend(transferred.footprint.notices),
                Err(terra_db::DbError::Constraint(key)) if key == "auction_closed" => {
                    return Ok(Saved::Replay("auction_closed"));
                }
                Err(err) => return Err(err).context("settle fire sale"),
            }
        }
        for (index, item) in world.ledger.iter().enumerate() {
            if done.contains(&index) {
                continue;
            }
            if anchor_of(item).is_some_and(|anchor| failed.contains(&anchor)) {
                metrics::counter!("terra_tick_charge_skipped_total", "kind" => item.kind.as_str())
                    .increment(1);
                continue;
            }
            match post_item(ctx, world, item, &mut effects).await? {
                Item::Short => return Ok(Saved::Replay("wallet_short")),
                Item::Posted | Item::Replayed => {}
            }
        }
        Ok(Saved::Done(effects))
    }

    enum Item {
        Posted,
        Replayed,
        Short,
    }

    /// Posts one ledger item in its own savepoint (inside `post_ex`).
    async fn post_item(
        ctx: &mut CityCtx,
        world: &World,
        item: &Posted,
        effects: &mut Effects,
    ) -> anyhow::Result<Item> {
        let key = crate::ledger::item_key(
            &item.stage,
            item.kind,
            world.city_id.get(),
            world.hour,
            &item.extra,
        );
        let lines: Vec<(LedgerAccount, Coins)> = item
            .lines
            .iter()
            .map(|(account, amount)| (*account, Coins::from_centi(*amount)))
            .collect();
        match crate::store::post_tx(
            &mut ctx.tx,
            item.kind,
            key,
            world.hour,
            world.city_id.get(),
            &lines,
        )
        .await
        {
            Ok(crate::store::Posted::Inserted) => {
                effects.posted.push(item.lines.clone());
                Ok(Item::Posted)
            }
            Ok(crate::store::Posted::Replayed) => Ok(Item::Replayed),
            Err(terra_db::DbError::InsufficientFunds) => {
                metrics::counter!("terra_tick_charge_declined_total", "kind" => item.kind.as_str())
                    .increment(1);
                Ok(Item::Short)
            }
            Err(err) => Err(err).with_context(|| format!("post {} {}", item.kind, item.extra)),
        }
    }

    fn holding_differs(change: &tw::HoldingChange) -> bool {
        change.condition_delta != 0.0
            || change.damage_delta != 0.0
            || change.tax_arrears_delta != 0
            || change.status.is_some()
            || change.insured.is_some()
            || change.arrears_since.is_some()
            || change.bankrupt_since.is_some()
            || change.fire_sale_price.is_some()
    }

    /// Hands the results of a saved stage to the context: wallets, notices,
    /// diary, events, metrics, avatar rows. Runs only after the stage's
    /// database writes are final.
    pub(super) fn apply_effects(
        ctx: &mut CityCtx,
        loaded: &World,
        world: &World,
        effects: &Effects,
    ) {
        for lines in &effects.posted {
            for (account, amount) in lines {
                if let LedgerAccount::Player(id) = account {
                    if let Some(wallet) = ctx.wallets.get_mut(id) {
                        *wallet = wallet.saturating_add(*amount);
                    }
                    ctx.wallet_changed.insert(*id);
                }
            }
        }
        keep_notices(ctx, &effects.notices);
        for biz in world.businesses.values() {
            if let Some(row) = ctx
                .businesses
                .iter_mut()
                .find(|row| row.business_id == biz.id)
            {
                row.quality = biz.quality;
            }
        }
        for deposit in world.deposits.values() {
            // The amount column is re-synced from the ledger after the stage's
            // interest is posted; see `pipeline::run`.
            ctx.deposit_touched.push(deposit.account);
        }
        ctx.diary.clear();
        if world.local_hour != 22 {
            for fact in &world.diary_buf {
                ctx.diary.push((fact.account, fact.body.clone()));
            }
        }
        for avatar in world.avatars.values() {
            let before = loaded.avatars.get(&avatar.id);
            if before
                .is_some_and(|b| b.housing == avatar.housing && b.home_plot == avatar.home_plot)
            {
                continue;
            }
            // Written by `finalize` as a compare-and-set against the loaded row.
            let home = avatar.home_plot.as_ref().map(|id| id.as_str().to_owned());
            if let Some(row) = ctx
                .avatars
                .iter_mut()
                .find(|row| row.account_id == avatar.id)
            {
                row.housing = avatar.housing;
                row.home_plot_id = home;
                row.dirty = true;
            }
        }
        for note in &world.notifications {
            ctx.push_notify(note.account, &note.kind, note.payload.clone());
        }
        for event in &world.events {
            ctx.events.push(crate::ctx::CityEvent {
                kind: event.kind.clone(),
                plot_id: event.plot_id.clone(),
                business_id: event.business_id.clone(),
                proposal_id: None,
                data: event.data.clone(),
            });
        }
        ctx.metrics.business_count = world.metrics.business_count;
        ctx.metrics.business_profit_total = world.metrics.business_profit_total;
        ctx.metrics.npc_spend_at_players = world.metrics.npc_spend_at_players;
        ctx.metrics.rent_paid = world.metrics.rent_paid;
        ctx.metrics.taxes_collected = world.metrics.taxes_collected;
        ctx.metrics.upkeep = world.metrics.upkeep;
        ctx.metrics.repairs = world.metrics.repairs;
        ctx.metrics.listings = world.metrics.listings;
        ctx.metrics.auctions_open = world.metrics.auctions_open;
        ctx.metrics.vacancy_rate = world.metrics.vacancy_rate;
        ctx.metrics.bankrupt_plots = world.metrics.bankrupt_plots;
        ctx.city.vacancy_rate = world.vacancy_rate;
    }

    fn skipped(row: &'static str) {
        metrics::counter!("terra_tick_write_skipped_total", "row" => row).increment(1);
        tracing::warn!(row, "row changed during the hour; tick write skipped");
    }

    fn keep_notices(ctx: &mut CityCtx, notices: &[lifecycle::Notice]) {
        for notice in notices {
            ctx.inserted_notices.push(InsertedNotice {
                account: notice.account,
                id: notice.id,
                kind: notice.kind.to_owned(),
                payload: notice.payload.clone(),
            });
        }
    }

    fn holding_change(before: &Holding, now: &Holding) -> tw::HoldingChange {
        tw::HoldingChange {
            plot_id: now.plot_id.as_str().to_owned(),
            owner_before: before.owner,
            status_before: before.status.as_str().to_owned(),
            condition_delta: now.condition - before.condition,
            damage_delta: now.damage - before.damage,
            tax_arrears_delta: now.tax_arrears - before.tax_arrears,
            status: (before.status != now.status).then(|| now.status.as_str().to_owned()),
            insured: (before.insured != now.insured).then_some((before.insured, now.insured)),
            arrears_since: (before.arrears_since != now.arrears_since).then_some(now.arrears_since),
            bankrupt_since: (before.bankrupt_since != now.bankrupt_since)
                .then_some(now.bankrupt_since),
            fire_sale_price: (before.fire_sale_price != now.fire_sale_price)
                .then_some(now.fire_sale_price),
            verify: false,
        }
    }

    async fn load_holdings(world: &mut World, ctx: &mut CityCtx) -> anyhow::Result<()> {
        for row in tw::holdings(&mut ctx.tx, ctx.city.id)
            .await
            .context("load holdings")?
        {
            let plot_id = plot(&row.plot_id)?;
            world.holdings.insert(
                plot_id.clone(),
                Holding {
                    plot_id,
                    owner: row.owner,
                    status: parse_or(&row.status, PlotStatus::Owned),
                    condition: f64::from(row.condition),
                    damage: f64::from(row.damage),
                    insured: row.insured,
                    frozen: row.frozen || ctx.holding_frozen(&row.plot_id),
                    tax_arrears: row.tax_arrears,
                    arrears_since: row.arrears_since,
                    bankrupt_since: row.bankrupt_since,
                    fire_sale_price: row.fire_sale_price,
                    value_centi: row.acquired_price,
                },
            );
        }
        Ok(())
    }

    async fn load_businesses(world: &mut World, ctx: &mut CityCtx) -> anyhow::Result<()> {
        for row in tw::businesses(&mut ctx.tx, ctx.city.id)
            .await
            .context("load businesses")?
        {
            world.businesses.insert(
                row.business_id,
                Biz {
                    id: row.business_id,
                    plot_id: plot(&row.plot_id)?,
                    owner: row.owner,
                    category: parse_or(&row.category, BusinessCategory::Cafe),
                    price: parse_or(&row.price_level, PriceLevel::Standard),
                    hours: parse_or(&row.hours, OpeningHours::Day),
                    staff: i32::from(row.staff),
                    quality: f64::from(row.quality),
                    status: parse_or(&row.status, BusinessStatus::Open),
                    area_m2: row.area_m2,
                    regulars: 0,
                    last_hint_day: row.last_hint_day,
                    lon: row.lon,
                    lat: row.lat,
                },
            );
        }
        Ok(())
    }

    async fn load_rentals(world: &mut World, ctx: &mut CityCtx) -> anyhow::Result<()> {
        for row in tw::rentals(&mut ctx.tx, ctx.city.id)
            .await
            .context("load rentals")?
        {
            world.rentals.insert(
                row.rental_id,
                Rental {
                    id: row.rental_id,
                    plot_id: plot(&row.plot_id)?,
                    landlord: row.landlord,
                    tenant: row.tenant,
                    tenant_npc: row.tenant_npc,
                    rent_per_day: row.rent_per_day,
                    market_rent: row.rent_per_day,
                    status: parse_or(&row.status, RentalStatus::Listed),
                    failed_days: i32::from(row.failed_days),
                    started_on: row.started_at.map(|ts| ts.date_naive()),
                },
            );
        }
        Ok(())
    }

    async fn load_auctions(world: &mut World, ctx: &mut CityCtx) -> anyhow::Result<()> {
        let closing_by = super::hour_end(world.hour)?;
        for row in tw::auctions(&mut ctx.tx, ctx.city.id, closing_by)
            .await
            .context("load auctions")?
        {
            world.auctions.insert(
                row.auction_id,
                Auction {
                    id: row.auction_id,
                    plot_id: plot(&row.plot_id)?,
                    kind: parse_or(&row.kind, AuctionKind::FireSale),
                    min_bid: row.min_bid,
                    ends_at: row.ends_at,
                    status: parse_or(&row.status, AuctionStatus::Open),
                    winner: row.winner,
                    winning_bid: row.winning_bid,
                },
            );
            for bid in row.bids {
                world.bids.push(Bid {
                    auction: row.auction_id,
                    bidder: bid.bidder,
                    amount: bid.amount,
                    placed_at: bid.placed_at,
                });
            }
        }
        Ok(())
    }

    async fn load_mortgages(world: &mut World, ctx: &mut CityCtx) -> anyhow::Result<()> {
        for row in tw::mortgages(&mut ctx.tx, ctx.city.id)
            .await
            .context("load mortgages")?
        {
            world.mortgages.insert(
                row.mortgage_id,
                Mortgage {
                    id: row.mortgage_id,
                    account: row.account_id,
                    plot_id: plot(&row.plot_id)?,
                    balance: row.balance,
                    apr: row.apr,
                    payment_per_day: row.payment_per_day,
                    status: row.status,
                    missed_days: i32::from(row.missed_days),
                },
            );
        }
        Ok(())
    }

    /// Deposits of the avatars in this city. Interest is paid in one city per
    /// account: the avatar's.
    async fn load_deposits(world: &mut World, ctx: &mut CityCtx) -> anyhow::Result<()> {
        for row in tw::deposits_of_avatars(&mut ctx.tx, ctx.city.id)
            .await
            .context("load deposits")?
        {
            world.deposits.insert(
                row.account_id,
                Deposit {
                    account: row.account_id,
                    amount: row.amount,
                    apr: row.apr,
                },
            );
        }
        Ok(())
    }

    async fn load_hazards(world: &mut World, ctx: &mut CityCtx) -> anyhow::Result<()> {
        for row in tw::hazards(&mut ctx.tx, ctx.city.id)
            .await
            .context("load hazards")?
        {
            world.hazards.push(Hazard {
                event_id: row.event_id.clone(),
                kind: parse_or(&row.kind, terra_core::domain::HazardKind::Storm),
                severity: f64::from(row.severity),
                processed: false,
            });
            for (plot_text, distance_km) in row.exposures {
                world.exposures.push(Exposure {
                    event_id: row.event_id.clone(),
                    plot_id: plot(&plot_text)?,
                    distance_km,
                });
            }
            for account in row.avatars {
                world.avatar_hazards.push(AvatarHazard {
                    event_id: row.event_id.clone(),
                    account,
                });
            }
        }
        Ok(())
    }

    async fn load_diary_days(world: &mut World, ctx: &mut CityCtx) -> anyhow::Result<()> {
        let ids: Vec<Uuid> = world.avatars.keys().map(|id| id.as_uuid()).collect();
        for (account, fact) in tw::diary_day(&mut ctx.tx, world.local_date, &ids)
            .await
            .context("load diary")?
        {
            world
                .diary_days
                .entry((account, world.local_date))
                .or_default()
                .push(fact);
        }
        Ok(())
    }

    /// Balances at the start of the stage, read in the stage's own
    /// transaction. `system:*` accounts keep no balance row; supply is
    /// `game.coin_supply()`, not a sum of these.
    async fn load_balances(world: &mut World, ctx: &mut CityCtx) -> anyhow::Result<()> {
        let mut accounts = Vec::new();
        for holding in world.holdings.values() {
            if let Some(owner) = holding.owner {
                accounts.push(LedgerAccount::Player(owner).to_string());
                accounts.push(LedgerAccount::Escrow(owner).to_string());
            }
        }
        for biz in world.businesses.values() {
            accounts.push(LedgerAccount::Player(biz.owner).to_string());
        }
        for rental in world.rentals.values() {
            if let Some(id) = rental.landlord {
                accounts.push(LedgerAccount::Player(id).to_string());
            }
            if let Some(id) = rental.tenant {
                accounts.push(LedgerAccount::Player(id).to_string());
            }
        }
        for id in world.deposits.keys() {
            accounts.push(LedgerAccount::Deposit(*id).to_string());
        }
        for bid in &world.bids {
            accounts.push(LedgerAccount::Escrow(bid.bidder).to_string());
            accounts.push(LedgerAccount::Player(bid.bidder).to_string());
        }
        for mortgage in world.mortgages.values() {
            accounts.push(LedgerAccount::Player(mortgage.account).to_string());
        }
        for id in ctx.wallets.keys() {
            accounts.push(LedgerAccount::Player(*id).to_string());
        }
        accounts.push(LedgerAccount::Treasury(ctx.city.id).to_string());
        accounts.sort();
        accounts.dedup();
        for (account, balance) in tw::balances_of(&mut ctx.tx, &accounts)
            .await
            .context("load balances")?
        {
            world.balances.insert(account, balance);
        }
        for (id, dep) in &world.deposits {
            world
                .balances
                .entry(LedgerAccount::Deposit(*id).to_string())
                .or_insert(dep.amount);
        }
        Ok(())
    }

    fn absorb_diary(world: &mut World, diary: &[(AccountId, Value)]) {
        for (account, body) in diary {
            world.diary_buf.push(Fact {
                account: *account,
                body: body.clone(),
            });
            if body.get("k").and_then(Value::as_str) != Some("visit") {
                continue;
            }
            if let Some(cat) = body.get("cat").and_then(Value::as_str)
                && let Ok(category) = cat.parse::<BusinessCategory>()
            {
                *world.avatar_visits.entry(category).or_default() += 1;
            }
            let price = body.get("price").and_then(Value::as_i64).unwrap_or(0);
            if price <= 0 {
                continue;
            }
            let Some(place) = body.get("place").and_then(Value::as_str) else {
                continue;
            };
            let Ok(id) = Uuid::parse_str(place) else {
                continue;
            };
            let business = BusinessId::from_uuid(id);
            if world.businesses.contains_key(&business) {
                *world.player_spend.entry(business).or_default() += price;
            }
        }
    }

    fn utc_midnight(day: NaiveDate) -> Option<DateTime<Utc>> {
        day.and_hms_opt(0, 0, 0)
            .map(|naive| Utc.from_utc_datetime(&naive))
    }

    fn share(budget: &Value, key: &str) -> f64 {
        budget.get(key).and_then(Value::as_f64).unwrap_or(0.0)
    }

    fn plot(text: &str) -> anyhow::Result<PlotId> {
        PlotId::new(text).context("plot id")
    }

    fn parse_or<T: FromStr>(text: &str, fallback: T) -> T {
        text.parse().unwrap_or(fallback)
    }

    fn i16_of(value: i32) -> i16 {
        i16::try_from(value).unwrap_or(i16::MAX)
    }

    #[allow(dead_code, reason = "names kept for the doc links above")]
    const fn _ids(_: CityId, _: MortgageId, _: RentalId) {}
}
