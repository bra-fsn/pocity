#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! In-memory city builder for stage tests.
//!
//! This stands in for `CityCtx` when the database runner is not available.
//! `run_hours` applies the T16 stages in pipeline order and checks that the
//! ledger still balances.

use std::sync::Arc;

use anyhow::Context;
use chrono::{NaiveDate, TimeZone, Utc};
use terra_core::cel::CompiledBundle;
use terra_core::config::Bundle;
use terra_core::domain::{
    AccountId, BusinessCategory, BusinessId, BusinessStatus, CityId, LedgerAccount, OpeningHours,
    PlotId, PlotStatus, PriceLevel, RentalId,
};
use terra_core::reality::RealitySnapshot;
use uuid::Uuid;

use crate::stages::bank::{
    Auction, Avatar, AvatarHazard, Bid, Biz, Deposit, Exposure, Hazard, Holding, Mortgage, Rental,
    World,
};
use crate::stages::{auctions, bank, bankruptcy, business, diary, hazards, npc_market, rent, tax};

/// Loads the repo config bundle.
pub fn bundle() -> Arc<CompiledBundle> {
    let dir = std::path::PathBuf::from("/home/bra/cvs/pocity/config");
    let loaded = Bundle::load_dir(&dir).expect("config bundle");
    Arc::new(CompiledBundle::compile(&loaded).expect("compiled bundle"))
}

/// Builds one city hour.
#[derive(Debug)]
pub struct CityBuilder {
    world: World,
}

impl CityBuilder {
    /// Budapest-sized defaults at 2026-01-01 00:00 UTC, which is also local midnight.
    pub fn new() -> Self {
        let hour = Utc
            .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
            .single()
            .expect("hour");
        let date = NaiveDate::from_ymd_opt(2026, 1, 1).expect("date");
        Self {
            world: World::blank(
                bundle(),
                Arc::new(RealitySnapshot::sample()),
                CityId::new(1_244_004),
                hour,
                0,
                date,
            ),
        }
    }

    /// Population used by category demand.
    #[must_use]
    pub fn population(mut self, population: f64) -> Self {
        self.world.population = population;
        self
    }

    /// Local hour, leaving the UTC timestamp unchanged.
    #[must_use]
    pub fn local_hour(mut self, hour: u8) -> Self {
        self.world.local_hour = hour;
        self
    }

    /// Mints `centi` into the player wallet.
    #[must_use]
    pub fn wallet(mut self, account: AccountId, centi: i64) -> Self {
        self.world.mint_setup(LedgerAccount::Player(account), centi);
        self
    }

    /// Mints a deposit.
    #[must_use]
    pub fn deposit(mut self, account: AccountId, amount: i64, apr: f64) -> Self {
        self.world
            .mint_setup(LedgerAccount::Deposit(account), amount);
        self.world.deposits.insert(
            account,
            Deposit {
                account,
                amount,
                apr,
            },
        );
        self
    }

    /// Inserts a holding. `value_centi` is the tax base.
    #[must_use]
    pub fn holding(mut self, holding: Holding) -> Self {
        self.world.holdings.insert(holding.plot_id.clone(), holding);
        self
    }

    /// Inserts a business.
    #[must_use]
    pub fn business(mut self, biz: Biz) -> Self {
        self.world.businesses.insert(biz.id, biz);
        self
    }

    /// Inserts a rental.
    #[must_use]
    pub fn rental(mut self, rental: Rental) -> Self {
        self.world.rentals.insert(rental.id, rental);
        self
    }

    /// Inserts an avatar.
    #[must_use]
    pub fn avatar(mut self, avatar: Avatar) -> Self {
        self.world.avatars.insert(avatar.id, avatar);
        self
    }

    /// Inserts a mortgage.
    #[must_use]
    pub fn mortgage(mut self, mortgage: Mortgage) -> Self {
        self.world.mortgages.insert(mortgage.id, mortgage);
        self
    }

    /// Inserts an auction and its bids.
    #[must_use]
    pub fn auction(mut self, auction: Auction, bids: Vec<Bid>) -> Self {
        self.world.auctions.insert(auction.id, auction);
        self.world.bids.extend(bids);
        self
    }

    /// Inserts a hazard and the plots it covers.
    #[must_use]
    pub fn hazard(
        mut self,
        hazard: Hazard,
        hits: Vec<Exposure>,
        people: Vec<AvatarHazard>,
    ) -> Self {
        self.world.hazards.push(hazard);
        self.world.exposures.extend(hits);
        self.world.avatar_hazards.extend(people);
        self
    }

    /// The city.
    #[must_use]
    pub fn build(self) -> World {
        self.world
    }
}

impl Default for CityBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Runs the T16 stages for `hours` consecutive hours.
pub fn run_hours(world: &mut World, hours: u32) -> anyhow::Result<()> {
    for _ in 0..hours {
        business::apply(world)?;
        rent::apply(world)?;
        tax::apply(world)?;
        bank::apply(world)?;
        npc_market::apply(world)?;
        auctions::apply(world)?;
        bankruptcy::apply(world)?;
        hazards::apply(world)?;
        diary::apply(world)?;
        diary::seal_hour(world);
        books_balance(world)?;
        world.advance_hour()?;
    }
    Ok(())
}

fn books_balance(world: &World) -> anyhow::Result<()> {
    let sum = world.balance_sum()?;
    if sum != 0 {
        anyhow::bail!("ledger accounts do not sum to 0 ({sum})");
    }
    let supply = world.supply()?;
    let mut held = 0i64;
    for (account, amount) in &world.balances {
        let parsed: LedgerAccount = account.parse().context("ledger account")?;
        if !matches!(parsed, LedgerAccount::Mint | LedgerAccount::Burn) {
            held = held.checked_add(*amount).context("held coins")?;
        }
    }
    if supply != held {
        anyhow::bail!("supply {supply} does not match held balances {held}");
    }
    Ok(())
}

/// Stable account id.
#[must_use]
pub fn account(n: u128) -> AccountId {
    AccountId::from_uuid(Uuid::from_u128(n))
}

/// Plot id `w{n}`.
#[must_use]
pub fn plot(n: u64) -> PlotId {
    PlotId::new(format!("w{n}")).expect("plot id")
}

/// Owned holding.
#[must_use]
pub fn owned(plot_id: PlotId, owner: AccountId, value_centi: i64) -> Holding {
    Holding {
        plot_id,
        owner: Some(owner),
        status: PlotStatus::Owned,
        condition: 1.0,
        damage: 0.0,
        insured: false,
        frozen: false,
        tax_arrears: 0,
        arrears_since: None,
        bankrupt_since: None,
        fire_sale_price: None,
        value_centi,
    }
}

/// Open café at the city centre.
#[must_use]
pub fn cafe(id: BusinessId, owner: AccountId, plot_id: PlotId) -> Biz {
    Biz {
        id,
        plot_id,
        owner,
        category: BusinessCategory::Cafe,
        price: PriceLevel::Standard,
        hours: OpeningHours::Day,
        staff: 3,
        quality: 0.5,
        status: BusinessStatus::Open,
        area_m2: 80.0,
        regulars: 0,
        last_hint_day: None,
        lon: 19.04,
        lat: 47.50,
    }
}

fn business_id(n: u128) -> BusinessId {
    BusinessId::from_uuid(Uuid::from_u128(n))
}

fn rental_id(n: u128) -> RentalId {
    RentalId::from_uuid(Uuid::from_u128(n))
}

#[cfg(test)]
mod tests {
    use super::{
        CityBuilder, account, books_balance, business_id, cafe, owned, plot, rental_id, run_hours,
    };
    use crate::ctx::Stage;
    use crate::stages::bank::{
        Auction, Avatar, Bid, Deposit, Exposure, Hazard, Mortgage, Rental, World,
    };
    use crate::stages::{
        auctions, bank, bankruptcy, business, diary, hazards, npc_market, rent, tax,
    };
    use chrono::{Duration, NaiveDate, TimeZone, Utc};
    use terra_core::domain::{
        AccountId, AuctionId, AuctionKind, AuctionStatus, HazardKind, Housing, LedgerAccount,
        LedgerKind, MortgageId, PlotId, PlotStatus, RentalId, RentalStatus,
    };
    use uuid::Uuid;

    #[test]
    fn stage_names() {
        assert_eq!(business::STAGE.name(), "business");
        assert_eq!(rent::STAGE.name(), "rent");
        assert_eq!(tax::STAGE.name(), "tax");
        assert_eq!(bank::STAGE.name(), "bank");
        assert_eq!(npc_market::STAGE.name(), "npc_market");
        assert_eq!(auctions::STAGE.name(), "auctions");
        assert_eq!(bankruptcy::STAGE.name(), "bankruptcy");
        assert_eq!(hazards::STAGE.name(), "hazards");
        assert_eq!(diary::STAGE.name(), "diary");
    }

    #[test]
    fn cafe_earns_npc_revenue_unless_avatar_visits_cover_demand() {
        let mut earning = cafe_city();
        earning.local_hour = 9;
        business::apply(&mut earning).expect("business");
        assert!(earning.volume(LedgerKind::NpcSaleRevenue) > 0);
        assert!(earning.hourly.iter().any(|row| row.customers > 0));
        let cap = earning.hourly[0].customers;
        assert!(cap <= 12, "customers stay inside café capacity, got {cap}");

        let mut covered = cafe_city();
        covered.local_hour = 9;
        covered
            .avatar_visits
            .insert(terra_core::domain::BusinessCategory::Cafe, 1_000_000);
        business::apply(&mut covered).expect("business");
        assert_eq!(covered.volume(LedgerKind::NpcSaleRevenue), 0);
    }

    #[test]
    fn rent_evicts_after_three_failures() {
        let tenant = account(2);
        let landlord = account(3);
        let home = plot(2);
        let mut world = CityBuilder::new()
            .wallet(landlord, 0)
            .avatar(Avatar {
                id: tenant,
                housing: Housing::Renter,
                home_plot: Some(home.clone()),
                workplace: None,
                food: 80.0,
                rest: 80.0,
                fun: 80.0,
            })
            .rental(Rental {
                id: rental_id(2),
                plot_id: home,
                landlord: Some(landlord),
                tenant: Some(tenant),
                tenant_npc: false,
                rent_per_day: 500,
                market_rent: 500,
                status: RentalStatus::Occupied,
                failed_days: 0,
                started_on: Some(NaiveDate::from_ymd_opt(2026, 1, 1).expect("date")),
            })
            .build();
        run_hours(&mut world, 49).expect("three midnights");
        let rental = world.rentals.get(&rental_id(2)).expect("rental");
        assert_eq!(rental.status, RentalStatus::Ended);
        assert_eq!(world.avatars[&tenant].housing, Housing::Homeless);
        assert!(
            world
                .notifications
                .iter()
                .any(|note| note.kind == "evicted")
        );
        assert!(
            world
                .notifications
                .iter()
                .any(|note| note.kind == "rent_due_failed")
        );
    }

    #[test]
    fn auction_tie_goes_to_the_earlier_bid() {
        let seller = account(4);
        let early = account(5);
        let late = account(6);
        let plot_id = plot(4);
        let auction = AuctionId::from_uuid(Uuid::from_u128(40));
        let start = Utc
            .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
            .single()
            .expect("ts");
        let mut world = CityBuilder::new()
            .holding(owned(plot_id.clone(), seller, 10_000))
            .auction(
                Auction {
                    id: auction,
                    plot_id: plot_id.clone(),
                    kind: AuctionKind::FireSale,
                    min_bid: 100,
                    ends_at: start,
                    status: AuctionStatus::Open,
                    winner: None,
                    winning_bid: None,
                },
                vec![
                    Bid {
                        auction,
                        bidder: late,
                        amount: 500,
                        placed_at: start + Duration::seconds(10),
                    },
                    Bid {
                        auction,
                        bidder: early,
                        amount: 500,
                        placed_at: start,
                    },
                ],
            )
            .build();
        world.mint_setup(LedgerAccount::Escrow(early), 500);
        world.mint_setup(LedgerAccount::Escrow(late), 500);
        world.holdings.get_mut(&plot_id).expect("plot").tax_arrears = 100;
        auctions::apply(&mut world).expect("settle");
        assert_eq!(world.holdings[&plot_id].owner, Some(early));
        assert_eq!(world.holdings[&plot_id].status, PlotStatus::Owned);
        assert_eq!(world.holdings[&plot_id].tax_arrears, 0);
        assert_eq!(world.balance(&LedgerAccount::Escrow(seller)), 400);
        assert_eq!(world.balance(&LedgerAccount::Treasury(world.city_id)), 100);
        assert_eq!(world.balance(&LedgerAccount::Player(late)), 500);
        assert!(
            world
                .notifications
                .iter()
                .any(|note| note.kind == "auction_won" && note.account == early)
        );
        assert!(
            world
                .notifications
                .iter()
                .any(|note| note.kind == "auction_lost")
        );
        books_balance(&world).expect("books");
    }

    #[test]
    fn bankruptcy_timeline_then_demolish_or_sale() {
        let broke = account(7);
        let plot_id = plot(7);
        let mut world = broke_city(broke, plot_id.clone());
        run_hours(&mut world, 30 * 24).expect("day 30");
        assert_eq!(world.holdings[&plot_id].status, PlotStatus::Owned);
        run_hours(&mut world, 1).expect("midnight 30");
        assert_eq!(world.holdings[&plot_id].status, PlotStatus::Bankrupt);
        assert!(
            world
                .auctions
                .values()
                .any(|auction| auction.plot_id == plot_id)
        );
        assert!(
            world
                .notifications
                .iter()
                .any(|note| note.kind == "bankrupt")
        );
        assert!(world.events.iter().any(|event| event.kind == "bankrupt"));

        let mut demolished = broke_city(broke, plot_id.clone());
        run_hours(&mut demolished, 120 * 24 + 1).expect("day 120");
        assert!(!demolished.holdings.contains_key(&plot_id));
        assert!(demolished.volume(LedgerKind::FireSale) > 0);
        assert!(demolished.balance(&LedgerAccount::Escrow(broke)) > 0);
        assert!(demolished.removed.iter().any(|id| id == &plot_id));

        let mut sold = broke_city(broke, plot_id.clone());
        let bot = account(8);
        run_hours_with(&mut sold, 120 * 24 + 1, |city| {
            place_bot_bid(city, bot);
        })
        .expect("sale");
        assert_eq!(
            sold.holdings.get(&plot_id).map(|row| row.status),
            Some(PlotStatus::Owned)
        );
        assert_eq!(sold.holdings[&plot_id].owner, Some(bot));
        assert!(sold.balance(&LedgerAccount::Escrow(broke)) > 0);
    }

    #[test]
    fn forty_day_city_reconciles() {
        let owner = account(10);
        let renter_a = account(11);
        let renter_b = account(12);
        let landlord = account(13);
        let broke = account(14);
        let cafe_plot = plot(10);
        let date = NaiveDate::from_ymd_opt(2026, 1, 1).expect("date");
        let listing = listing_that_fills(date);
        let mut world = CityBuilder::new()
            .population(2_000.0)
            .wallet(owner, 5_000_000)
            .wallet(renter_a, 100_000)
            .wallet(renter_b, 100_000)
            .wallet(landlord, 1_000)
            .business(cafe(business_id(10), owner, cafe_plot.clone()))
            .holding(owned(cafe_plot, owner, 1_000_000))
            .rental(Rental {
                id: rental_id(11),
                plot_id: plot(11),
                landlord: Some(account(1)),
                tenant: Some(renter_a),
                tenant_npc: false,
                rent_per_day: 200,
                market_rent: 200,
                status: RentalStatus::Occupied,
                failed_days: 0,
                started_on: Some(date),
            })
            .rental(Rental {
                id: rental_id(12),
                plot_id: plot(12),
                landlord: None,
                tenant: Some(renter_b),
                tenant_npc: false,
                rent_per_day: 200,
                market_rent: 200,
                status: RentalStatus::Occupied,
                failed_days: 0,
                started_on: Some(date),
            })
            .rental(Rental {
                id: listing,
                plot_id: plot(13),
                landlord: Some(landlord),
                tenant: None,
                tenant_npc: false,
                rent_per_day: 1,
                market_rent: 10_000,
                status: RentalStatus::Listed,
                failed_days: 0,
                started_on: None,
            })
            .avatar(Avatar {
                id: renter_a,
                housing: Housing::Renter,
                home_plot: Some(plot(11)),
                workplace: None,
                food: 70.0,
                rest: 70.0,
                fun: 70.0,
            })
            .avatar(Avatar {
                id: renter_b,
                housing: Housing::Renter,
                home_plot: Some(plot(12)),
                workplace: None,
                food: 70.0,
                rest: 70.0,
                fun: 70.0,
            })
            .holding({
                let mut row = owned(plot(14), broke, 36_500_000);
                row.tax_arrears = 0;
                row
            })
            .build();
        run_hours(&mut world, 40 * 24).expect("40 days");
        assert!(
            world.volume(LedgerKind::NpcSaleRevenue) > 0,
            "café npc revenue"
        );
        let filled = world.rentals.get(&listing).expect("listing");
        assert!(filled.tenant_npc, "npc tenant");
        assert_eq!(filled.status, RentalStatus::Occupied);
        assert_eq!(world.holdings[&plot(14)].status, PlotStatus::Bankrupt);
        assert!(world.auctions.values().any(|auction| {
            auction.plot_id == plot(14) && auction.status == AuctionStatus::Open
        }));
        books_balance(&world).expect("40 day books");
    }

    #[test]
    fn repeating_an_hour_does_not_double_pay() {
        let mut once = cafe_city();
        once.local_hour = 10;
        business::apply(&mut once).expect("once");
        let paid = once.volume(LedgerKind::NpcSaleRevenue);
        business::apply(&mut once).expect("twice");
        assert_eq!(once.volume(LedgerKind::NpcSaleRevenue), paid);
    }

    #[test]
    fn two_cities_stay_in_lockstep() {
        let mut left = cafe_city();
        let mut right = cafe_city();
        run_hours(&mut left, 48).expect("left");
        run_hours(&mut right, 48).expect("right");
        assert_eq!(left.ledger.len(), right.ledger.len());
        for (a, b) in left.ledger.iter().zip(&right.ledger) {
            assert_eq!(a.key, b.key);
            assert_eq!(a.lines, b.lines);
        }
    }

    #[test]
    fn frozen_plot_skips_tax_and_hazard() {
        let owner = account(20);
        let plot_id = plot(20);
        let mut holding = owned(plot_id.clone(), owner, 36_500_000);
        holding.frozen = true;
        holding.insured = false;
        let mut world = CityBuilder::new().holding(holding).build();
        tax::apply(&mut world).expect("tax");
        assert_eq!(world.holdings[&plot_id].tax_arrears, 0);
        assert!((world.holdings[&plot_id].condition - 1.0).abs() < 1e-9);

        let mut hit = CityBuilder::new()
            .holding({
                let mut row = owned(plot_id.clone(), owner, 36_500_000);
                row.frozen = true;
                row
            })
            .hazard(
                Hazard {
                    event_id: String::from("usgs:1"),
                    kind: HazardKind::Earthquake,
                    severity: 1.0,
                    processed: false,
                },
                vec![Exposure {
                    event_id: String::from("usgs:1"),
                    plot_id: plot_id.clone(),
                    distance_km: 0.0,
                }],
                vec![],
            )
            .build();
        hazards::apply(&mut hit).expect("hazard");
        assert!((hit.holdings[&plot_id].damage).abs() < 1e-9);
    }

    #[test]
    fn deposit_interest_is_minted_into_the_deposit() {
        let saver = account(21);
        let mut world = CityBuilder::new().deposit(saver, 1_000_000, 0.055).build();
        let before = world.balance(&LedgerAccount::Deposit(saver));
        bank::apply(&mut world).expect("interest");
        assert!(world.balance(&LedgerAccount::Deposit(saver)) > before);
        assert!(world.volume(LedgerKind::DepositInterest) > 0);
        assert_eq!(world.balance(&LedgerAccount::Player(saver)), 0);
        books_balance(&world).expect("books");
    }

    #[test]
    fn diary_keeps_three_or_four_facts_and_notifies_choices() {
        let person = account(22);
        let mut world = CityBuilder::new()
            .local_hour(22)
            .avatar(Avatar {
                id: person,
                housing: Housing::Homeless,
                home_plot: None,
                workplace: None,
                food: 90.0,
                rest: 90.0,
                fun: 90.0,
            })
            .build();
        world.fact(
            person,
            serde_json::json!({"k": "visit", "place": "n1", "new": true, "price": 100}),
        );
        diary::apply(&mut world).expect("diary");
        let facts = world
            .diary_days
            .get(&(person, world.local_date))
            .expect("day");
        assert!((3..=4).contains(&facts.len()), "{}", facts.len());
        assert!(facts.iter().any(|fact| fact["k"] == "weather"));
        assert!(facts.iter().any(|fact| fact["k"] == "mood"));

        let mut morning = CityBuilder::new()
            .local_hour(7)
            .avatar(Avatar {
                id: person,
                housing: Housing::Homeless,
                home_plot: None,
                workplace: None,
                food: 50.0,
                rest: 50.0,
                fun: 50.0,
            })
            .build();
        diary::apply(&mut morning).expect("choice");
        assert!(
            morning
                .notifications
                .iter()
                .any(|note| note.kind == "choice_ready")
        );
    }

    fn cafe_city() -> World {
        let owner = account(1);
        let plot_id = plot(1);
        CityBuilder::new()
            .population(2_000.0)
            .wallet(owner, 5_000_000)
            .business(cafe(business_id(1), owner, plot_id.clone()))
            .holding(owned(plot_id, owner, 1_000_000))
            .build()
    }

    fn broke_city(owner: AccountId, plot_id: PlotId) -> World {
        let mut holding = owned(plot_id, owner, 36_500_000);
        holding.tax_arrears = 0;
        CityBuilder::new().holding(holding).build()
    }

    fn listing_that_fills(date: NaiveDate) -> RentalId {
        for n in 1..5_000u128 {
            let id = RentalId::from_uuid(Uuid::from_u128(n));
            if rent::fill_roll(id, date) < 0.6 {
                return id;
            }
        }
        panic!("no rental id rolls under 0.6");
    }

    fn place_bot_bid(world: &mut World, bot: AccountId) {
        let Some(auction) = world
            .auctions
            .values()
            .find(|row| row.status == AuctionStatus::Open)
            .cloned()
        else {
            return;
        };
        if world.bids.iter().any(|bid| bid.auction == auction.id) {
            return;
        }
        world.mint_setup(LedgerAccount::Escrow(bot), auction.min_bid);
        world.bids.push(Bid {
            auction: auction.id,
            bidder: bot,
            amount: auction.min_bid,
            placed_at: world.hour,
        });
    }

    fn run_hours_with(
        world: &mut World,
        hours: u32,
        mut hook: impl FnMut(&mut World),
    ) -> anyhow::Result<()> {
        for _ in 0..hours {
            business::apply(world)?;
            rent::apply(world)?;
            tax::apply(world)?;
            bank::apply(world)?;
            npc_market::apply(world)?;
            auctions::apply(world)?;
            bankruptcy::apply(world)?;
            hazards::apply(world)?;
            diary::apply(world)?;
            diary::seal_hour(world);
            hook(world);
            books_balance(world)?;
            world.advance_hour()?;
        }
        Ok(())
    }

    #[test]
    fn mortgage_default_sets_arrears() {
        let owner = account(30);
        let plot_id = plot(30);
        let mut world = CityBuilder::new()
            .holding(owned(plot_id.clone(), owner, 1_000_000))
            .mortgage(Mortgage {
                id: MortgageId::from_uuid(Uuid::from_u128(30)),
                account: owner,
                plot_id: plot_id.clone(),
                balance: 50_000,
                apr: 0.08,
                payment_per_day: 500,
                status: String::from("active"),
                missed_days: 29,
            })
            .build();
        bank::apply(&mut world).expect("default");
        assert_eq!(
            world.mortgages.values().next().expect("loan").status,
            "defaulted"
        );
        assert!(world.holdings[&plot_id].tax_arrears > 0);
        assert!(world.holdings[&plot_id].arrears_since.is_some());
    }

    #[allow(dead_code)]
    fn _deposit_ty(row: &Deposit) -> AccountId {
        row.account
    }
}
