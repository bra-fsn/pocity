//! In-memory checks for the market rules. `terra-db` and `terra-core::economy`
//! are mocked here; the live adapters call them when those crates are present.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use serde_json::Value;
use uuid::Uuid;

use async_trait::async_trait;
use terra_core::domain::{
    AccountId, AuctionId, AuctionKind, AuctionStatus, CityId, Coins, Housing, LedgerAccount,
    LedgerKind, MortgageId, PlotId, PlotKind, PlotStatus, RentalId, RentalStatus,
};
use terra_core::reality::RealitySnapshot;

use super::super::model::{
    Auction, AvatarSnap, BBox, Bid, CitySnap, ClusterBody, Holding, Listing, Mortgage, PlotSnap,
    Rental,
};
use super::super::pricing::Pricing;
use super::super::rules::{self, Rates};
use super::super::store::MarketStore;
use super::{
    Upgrade, auctions, buy, buy_listing, buyable, create_listing, deposit, holdings, insure,
    list_units, mortgages, my_rentals, place_bid, quote, rent, repair, search, sell_back, upgrade,
    wallet, withdraw,
};
use crate::error::ApiError;

struct Fixed {
    rates: Rates,
    value: Coins,
}

impl Pricing for Fixed {
    fn rates(&self) -> &Rates {
        &self.rates
    }

    fn value(
        &self,
        _plot: &PlotSnap,
        _city: &CitySnap,
        _reality: &RealitySnapshot,
    ) -> Result<Coins, ApiError> {
        Ok(self.value)
    }
}

struct Mem {
    plots: HashMap<PlotId, PlotSnap>,
    holdings: HashMap<PlotId, Holding>,
    cities: HashMap<i64, CitySnap>,
    reality: RealitySnapshot,
    avatars: HashMap<AccountId, AvatarSnap>,
    balances: HashMap<String, i64>,
    idem: HashSet<Uuid>,
    ledger: Vec<(String, Vec<(String, i64)>)>,
    listings: HashMap<PlotId, Listing>,
    auctions: HashMap<AuctionId, Auction>,
    bids: HashMap<AuctionId, Vec<Bid>>,
    rentals: HashMap<RentalId, Rental>,
    mortgages: Vec<Mortgage>,
    deposit_aprs: HashMap<AccountId, f64>,
    names: HashMap<AccountId, String>,
    pois: HashMap<String, (f64, f64)>,
    businesses: HashSet<PlotId>,
}

impl Mem {
    fn fund(&mut self, account: AccountId, centi: i64) {
        let player = LedgerAccount::Player(account).to_string();
        let mint = LedgerAccount::Mint.to_string();
        *self.balances.entry(player).or_insert(0) += centi;
        *self.balances.entry(mint).or_insert(0) -= centi;
    }

    fn supply(&self) -> i64 {
        let mint = self
            .balances
            .get(&LedgerAccount::Mint.to_string())
            .copied()
            .unwrap_or(0);
        let burn = self
            .balances
            .get(&LedgerAccount::Burn.to_string())
            .copied()
            .unwrap_or(0);
        -mint - burn
    }
}

#[async_trait]
impl MarketStore for Mem {
    async fn plot(&mut self, plot_id: &PlotId) -> Result<Option<PlotSnap>, ApiError> {
        Ok(self.plots.get(plot_id).cloned())
    }

    async fn holding(&mut self, plot_id: &PlotId) -> Result<Option<Holding>, ApiError> {
        Ok(self.holdings.get(plot_id).cloned())
    }

    async fn city(&mut self, city_id: CityId) -> Result<CitySnap, ApiError> {
        self.cities
            .get(&city_id.get())
            .cloned()
            .ok_or(ApiError::NotFound)
    }

    async fn reality(&mut self, _country: &str) -> Result<RealitySnapshot, ApiError> {
        Ok(self.reality.clone())
    }

    async fn avatar(&mut self, account: AccountId) -> Result<Option<AvatarSnap>, ApiError> {
        Ok(self.avatars.get(&account).cloned())
    }

    async fn set_home(
        &mut self,
        account: AccountId,
        housing: Housing,
        home: Option<PlotId>,
        at: Option<(f64, f64)>,
    ) -> Result<(), ApiError> {
        let avatar = self.avatars.get_mut(&account).ok_or(ApiError::NotFound)?;
        avatar.housing = housing;
        avatar.home_plot_id = home;
        if let Some((lon, lat)) = at {
            avatar.lon = lon;
            avatar.lat = lat;
        }
        Ok(())
    }

    async fn poi_lonlat(&mut self, poi_id: &str) -> Result<Option<(f64, f64)>, ApiError> {
        Ok(self.pois.get(poi_id).copied())
    }

    async fn posted(&mut self, idem: Uuid) -> Result<bool, ApiError> {
        Ok(self.idem.contains(&idem))
    }

    async fn balance(&mut self, account: LedgerAccount) -> Result<Coins, ApiError> {
        let centi = self
            .balances
            .get(&account.to_string())
            .copied()
            .unwrap_or(0);
        Ok(Coins::from_centi(centi))
    }

    async fn post(
        &mut self,
        kind: LedgerKind,
        idem: Uuid,
        _city: Option<CityId>,
        _plot: Option<&PlotId>,
        _meta: Value,
        lines: &[(LedgerAccount, Coins)],
    ) -> Result<bool, ApiError> {
        if !self.idem.insert(idem) {
            return Ok(false);
        }
        let mut stored = Vec::new();
        for (account, amount) in lines {
            let key = account.to_string();
            *self.balances.entry(key.clone()).or_insert(0) += amount.centi();
            stored.push((key, amount.centi()));
        }
        self.ledger.push((kind.as_str().to_owned(), stored));
        Ok(true)
    }

    async fn insert_holding(
        &mut self,
        plot: &PlotSnap,
        owner: AccountId,
        price: Coins,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        let city_id = plot.city_id.ok_or(ApiError::NotFound)?;
        self.holdings.insert(
            plot.plot_id.clone(),
            holding(plot.plot_id.clone(), owner, city_id, price, now),
        );
        Ok(())
    }

    async fn release_plot(
        &mut self,
        plot_id: &PlotId,
        _now: DateTime<Utc>,
    ) -> Result<Vec<AccountId>, ApiError> {
        let mut tenants = Vec::new();
        for row in self.rentals.values_mut() {
            if row.plot_id != *plot_id || row.status == RentalStatus::Ended {
                continue;
            }
            if let Some(tenant) = row.tenant {
                tenants.push(tenant);
            }
            row.status = RentalStatus::Ended;
            row.tenant = None;
        }
        self.businesses.remove(plot_id);
        self.listings.remove(plot_id);
        self.holdings.remove(plot_id);
        Ok(tenants)
    }

    async fn transfer_plot(
        &mut self,
        plot_id: &PlotId,
        seller: AccountId,
        buyer: AccountId,
        price: Coins,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        let row = self.holdings.get_mut(plot_id).ok_or(ApiError::NotFound)?;
        row.owner = Some(buyer);
        row.status = PlotStatus::Owned;
        row.acquired_price = price;
        row.acquired_at = now;
        self.listings.remove(plot_id);
        self.businesses.remove(plot_id);
        for rental in self.rentals.values_mut() {
            if rental.plot_id == *plot_id && rental.status != RentalStatus::Ended {
                rental.landlord = Some(buyer);
            }
        }
        if let Some(avatar) = self.avatars.get_mut(&seller)
            && avatar.home_plot_id.as_ref() == Some(plot_id)
        {
            avatar.housing = Housing::Homeless;
            avatar.home_plot_id = None;
        }
        Ok(())
    }

    async fn set_insured(&mut self, plot_id: &PlotId, on: bool) -> Result<(), ApiError> {
        self.holdings
            .get_mut(plot_id)
            .ok_or(ApiError::NotFound)?
            .insured = on;
        Ok(())
    }

    async fn set_condition(&mut self, plot_id: &PlotId, condition: f64) -> Result<(), ApiError> {
        self.holdings
            .get_mut(plot_id)
            .ok_or(ApiError::NotFound)?
            .condition = condition;
        Ok(())
    }

    async fn add_floor(&mut self, plot_id: &PlotId) -> Result<(), ApiError> {
        let row = self.holdings.get_mut(plot_id).ok_or(ApiError::NotFound)?;
        row.floors_added = row.floors_added.saturating_add(1);
        Ok(())
    }

    async fn set_style(&mut self, plot_id: &PlotId, style: Value) -> Result<(), ApiError> {
        self.holdings
            .get_mut(plot_id)
            .ok_or(ApiError::NotFound)?
            .style = style;
        Ok(())
    }

    async fn set_damage(&mut self, plot_id: &PlotId, damage: f64) -> Result<(), ApiError> {
        self.holdings
            .get_mut(plot_id)
            .ok_or(ApiError::NotFound)?
            .damage = damage;
        Ok(())
    }

    async fn listing(&mut self, plot_id: &PlotId) -> Result<Option<Listing>, ApiError> {
        Ok(self.listings.get(plot_id).cloned())
    }

    async fn insert_listing(
        &mut self,
        plot_id: &PlotId,
        seller: AccountId,
        ask: Coins,
    ) -> Result<(), ApiError> {
        self.listings.insert(
            plot_id.clone(),
            Listing {
                plot_id: plot_id.clone(),
                seller,
                ask_price: ask,
            },
        );
        Ok(())
    }

    async fn delete_listing(&mut self, plot_id: &PlotId) -> Result<(), ApiError> {
        self.listings.remove(plot_id);
        Ok(())
    }

    async fn auction(&mut self, id: AuctionId) -> Result<Option<Auction>, ApiError> {
        Ok(self.auctions.get(&id).cloned())
    }

    async fn open_auction(&mut self, plot_id: &PlotId) -> Result<Option<Auction>, ApiError> {
        Ok(self
            .auctions
            .values()
            .find(|row| row.plot_id == *plot_id && row.status == AuctionStatus::Open)
            .cloned())
    }

    async fn auctions_in_bbox(&mut self, bbox: BBox) -> Result<Vec<Auction>, ApiError> {
        Ok(self
            .auctions
            .values()
            .filter(|row| in_bbox(row.lon, row.lat, bbox))
            .cloned()
            .collect())
    }

    async fn bids(&mut self, auction: AuctionId) -> Result<Vec<Bid>, ApiError> {
        Ok(self.bids.get(&auction).cloned().unwrap_or_default())
    }

    async fn upsert_bid(
        &mut self,
        auction: AuctionId,
        bidder: AccountId,
        amount: Coins,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        let rows = self.bids.entry(auction).or_default();
        if let Some(existing) = rows.iter_mut().find(|row| row.bidder == bidder) {
            existing.amount = amount;
            existing.placed_at = now;
        } else {
            rows.push(Bid {
                bidder,
                amount,
                placed_at: now,
            });
        }
        Ok(())
    }

    async fn rentals_for_plot(&mut self, plot_id: &PlotId) -> Result<Vec<Rental>, ApiError> {
        Ok(self
            .rentals
            .values()
            .filter(|row| row.plot_id == *plot_id)
            .cloned()
            .collect())
    }

    async fn rental(&mut self, id: RentalId) -> Result<Option<Rental>, ApiError> {
        Ok(self.rentals.get(&id).cloned())
    }

    async fn rental_for_tenant(&mut self, account: AccountId) -> Result<Option<Rental>, ApiError> {
        Ok(self
            .rentals
            .values()
            .find(|row| row.tenant == Some(account) && row.status == RentalStatus::Occupied)
            .cloned())
    }

    async fn insert_rental(&mut self, rental: Rental) -> Result<(), ApiError> {
        self.rentals.insert(rental.rental_id, rental);
        Ok(())
    }

    async fn occupy_rental(
        &mut self,
        id: RentalId,
        tenant: AccountId,
        _now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        let row = self.rentals.get_mut(&id).ok_or(ApiError::NotFound)?;
        row.tenant = Some(tenant);
        row.tenant_npc = false;
        row.status = RentalStatus::Occupied;
        Ok(())
    }

    async fn end_rental(&mut self, id: RentalId, _now: DateTime<Utc>) -> Result<(), ApiError> {
        let row = self.rentals.get_mut(&id).ok_or(ApiError::NotFound)?;
        row.status = RentalStatus::Ended;
        row.tenant = None;
        Ok(())
    }

    async fn delete_rental(&mut self, id: RentalId) -> Result<(), ApiError> {
        self.rentals.remove(&id);
        Ok(())
    }

    async fn listed_in_bbox(
        &mut self,
        bbox: BBox,
        max_rent: Option<Coins>,
        min_area: Option<f64>,
    ) -> Result<Vec<Rental>, ApiError> {
        Ok(self
            .rentals
            .values()
            .filter(|row| listed_visible(row, bbox, max_rent, min_area))
            .cloned()
            .collect())
    }

    async fn clusters_in_bbox(
        &mut self,
        bbox: BBox,
        grid_deg: f64,
        max_rent: Option<Coins>,
        min_area: Option<f64>,
    ) -> Result<Vec<ClusterBody>, ApiError> {
        let mut cells: HashMap<(i64, i64), ClusterBody> = HashMap::new();
        for row in self.rentals.values() {
            if !listed_visible(row, bbox, max_rent, min_area) {
                continue;
            }
            let lon = rules::snap_grid(row.lon, grid_deg);
            let lat = rules::snap_grid(row.lat, grid_deg);
            let key = (cell(lon, grid_deg), cell(lat, grid_deg));
            let rent = row.rent_per_day.centi();
            cells
                .entry(key)
                .and_modify(|cluster| {
                    cluster.count = cluster.count.saturating_add(1);
                    cluster.min_rent = cluster.min_rent.min(rent);
                    cluster.max_rent = cluster.max_rent.max(rent);
                })
                .or_insert(ClusterBody {
                    lon,
                    lat,
                    count: 1,
                    min_rent: rent,
                    max_rent: rent,
                });
        }
        Ok(cells.into_values().collect())
    }

    async fn npc_residential(&mut self, bbox: BBox, limit: i64) -> Result<Vec<PlotSnap>, ApiError> {
        Ok(self
            .npc_plots(bbox)
            .filter(|plot| plot.kind == PlotKind::Residential || plot.kind == PlotKind::Mixed)
            .take(usize_from_i64(limit))
            .collect())
    }

    async fn buyable_plots(&mut self, bbox: BBox, limit: i64) -> Result<Vec<PlotSnap>, ApiError> {
        Ok(self
            .npc_plots(bbox)
            .filter(|plot| plot.kind != PlotKind::Civic && plot.civic_kind.is_none())
            .take(usize_from_i64(limit))
            .collect())
    }

    async fn insert_mortgage(&mut self, mortgage: Mortgage) -> Result<(), ApiError> {
        self.mortgages.push(mortgage);
        Ok(())
    }

    async fn mortgages_for(&mut self, account: AccountId) -> Result<Vec<Mortgage>, ApiError> {
        Ok(self
            .mortgages
            .iter()
            .filter(|row| row.account_id == account)
            .cloned()
            .collect())
    }

    async fn repay_mortgage(&mut self, id: MortgageId) -> Result<(), ApiError> {
        let row = self
            .mortgages
            .iter_mut()
            .find(|row| row.mortgage_id == id)
            .ok_or(ApiError::NotFound)?;
        row.balance = Coins::ZERO;
        row.status = "repaid".to_owned();
        Ok(())
    }

    async fn deposit_apr(&mut self, account: AccountId) -> Result<Option<f64>, ApiError> {
        Ok(self.deposit_aprs.get(&account).copied())
    }

    async fn set_deposit(
        &mut self,
        account: AccountId,
        amount: Coins,
        apr: f64,
    ) -> Result<(), ApiError> {
        self.deposit_aprs.insert(account, apr);
        let _ = amount;
        Ok(())
    }

    async fn holdings_for(&mut self, account: AccountId) -> Result<Vec<Holding>, ApiError> {
        Ok(self
            .holdings
            .values()
            .filter(|row| row.owner == Some(account))
            .cloned()
            .collect())
    }

    async fn landlord_rentals(&mut self, account: AccountId) -> Result<Vec<Rental>, ApiError> {
        Ok(self
            .rentals
            .values()
            .filter(|row| row.landlord == Some(account) && row.status != RentalStatus::Ended)
            .cloned()
            .collect())
    }

    async fn display_name(&mut self, account: AccountId) -> Result<Option<String>, ApiError> {
        Ok(self.names.get(&account).cloned())
    }
}

impl Mem {
    fn npc_plots(&self, bbox: BBox) -> impl Iterator<Item = PlotSnap> + '_ {
        self.plots
            .values()
            .filter(move |plot| {
                !self.holdings.contains_key(&plot.plot_id) && in_bbox(plot.lon, plot.lat, bbox)
            })
            .cloned()
    }
}

fn listed_visible(
    row: &Rental,
    bbox: BBox,
    max_rent: Option<Coins>,
    min_area: Option<f64>,
) -> bool {
    row.status == RentalStatus::Listed
        && in_bbox(row.lon, row.lat, bbox)
        && max_rent.is_none_or(|cap| row.rent_per_day <= cap)
        && min_area.is_none_or(|floor| row.area_m2 >= floor)
}

fn in_bbox(lon: f64, lat: f64, bbox: BBox) -> bool {
    lon >= bbox.west && lon <= bbox.east && lat >= bbox.south && lat <= bbox.north
}

fn cell(coord: f64, grid: f64) -> i64 {
    if grid <= 0.0 || !coord.is_finite() {
        return 0;
    }
    let floored = (coord / grid).floor();
    #[allow(clippy::cast_possible_truncation)]
    {
        floored as i64
    }
}

fn usize_from_i64(value: i64) -> usize {
    usize::try_from(value).unwrap_or(0)
}

fn holding(
    plot_id: PlotId,
    owner: AccountId,
    city_id: CityId,
    price: Coins,
    now: DateTime<Utc>,
) -> Holding {
    Holding {
        plot_id,
        owner: Some(owner),
        status: PlotStatus::Owned,
        city_id,
        acquired_at: now,
        acquired_price: price,
        condition: 1.0,
        damage: 0.0,
        floors_added: 0,
        quality_level: 0,
        style: Value::Object(serde_json::Map::new()),
        insured: false,
        tax_arrears: Coins::ZERO,
        arrears_since: None,
        frozen: false,
    }
}

struct Scene {
    mem: Mem,
    pricing: Fixed,
    buyer: AccountId,
    plot_id: PlotId,
    now: DateTime<Utc>,
    city_id: CityId,
}

fn scene() -> Scene {
    let chrono::LocalResult::Single(now) = Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0) else {
        panic!("timestamp")
    };
    let buyer = AccountId::from_uuid(Uuid::from_u128(1));
    let plot_id = match PlotId::new("w100") {
        Ok(id) => id,
        Err(err) => panic!("plot: {err}"),
    };
    let city_id = CityId::new(1_244_004);
    let mut mem = Mem {
        plots: HashMap::new(),
        holdings: HashMap::new(),
        cities: HashMap::new(),
        reality: RealitySnapshot::sample(),
        avatars: HashMap::new(),
        balances: HashMap::new(),
        idem: HashSet::new(),
        ledger: Vec::new(),
        listings: HashMap::new(),
        auctions: HashMap::new(),
        bids: HashMap::new(),
        rentals: HashMap::new(),
        mortgages: Vec::new(),
        deposit_aprs: HashMap::new(),
        names: HashMap::new(),
        pois: HashMap::new(),
        businesses: HashSet::new(),
    };
    mem.plots.insert(
        plot_id.clone(),
        building(
            plot_id.clone(),
            city_id,
            PlotKind::Residential,
            19.05,
            47.50,
            1_000.0,
            true,
        ),
    );
    mem.cities.insert(city_id.get(), city(city_id));
    mem.avatars
        .insert(buyer, avatar(buyer, city_id, 19.05, 47.50));
    mem.names.insert(buyer, "Sunny Bear".to_owned());
    Scene {
        mem,
        pricing: Fixed {
            rates: Rates::contract_defaults(),
            value: Coins::from_centi(1_000_000),
        },
        buyer,
        plot_id,
        now,
        city_id,
    }
}

fn building(
    plot_id: PlotId,
    city_id: CityId,
    kind: PlotKind,
    lon: f64,
    lat: f64,
    area: f64,
    buildable: bool,
) -> PlotSnap {
    PlotSnap {
        plot_id,
        city_id: Some(city_id),
        kind,
        area_m2: area,
        height_m: 8.0,
        levels: 2,
        condition: 1.0,
        damage: 0.0,
        floors_added: 0,
        quality_level: 0,
        slope_deg: 1.0,
        distance_to_center_km: 0.0,
        buildable,
        civic_kind: None,
        category: None,
        lon,
        lat,
        address: None,
        npc: true,
    }
}

fn city(city_id: CityId) -> CitySnap {
    CitySnap {
        city_id,
        country: "HU".to_owned(),
        tz: "Europe/Budapest".to_owned(),
        population: 1_700_000.0,
        area_km2: 525.0,
        members: 4,
        price_index: 1.0,
        wage_index: 1.0,
        vacancy_rate: 0.05,
        property_tax_rate: 0.006,
        sales_tax_rate: 0.08,
        center_lon: 19.05,
        center_lat: 47.50,
    }
}

fn avatar(account: AccountId, city_id: CityId, lon: f64, lat: f64) -> AvatarSnap {
    AvatarSnap {
        account_id: account,
        city_id,
        lon,
        lat,
        home_plot_id: None,
        housing: Housing::Homeless,
        workplace_poi_id: None,
    }
}

fn must<T>(result: Result<T, ApiError>) -> T {
    match result {
        Ok(value) => value,
        Err(err) => panic!("unexpected error: {err:?}"),
    }
}

fn narrow() -> BBox {
    BBox {
        west: 19.04,
        south: 47.49,
        east: 19.06,
        north: 47.51,
    }
}

fn wide() -> BBox {
    BBox {
        west: 18.5,
        south: 47.0,
        east: 19.5,
        north: 48.0,
    }
}

#[tokio::test]
async fn buy_then_sell_back_returns_seventy_five_percent() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 1_000_000);
    let idem = Uuid::from_u128(10);
    must(
        buy(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Some(Coins::from_centi(1_000_000)),
            false,
            idem,
            false,
            scene.now,
        )
        .await,
    );
    let idem_sell = Uuid::from_u128(11);
    must(
        sell_back(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            false,
            idem_sell,
            scene.now,
        )
        .await,
    );
    let purse = must(wallet(&mut scene.mem, scene.buyer).await);
    assert_eq!(purse.balance, 750_000);
    assert!(scene.mem.holdings.is_empty());
    assert_eq!(scene.mem.supply(), 750_000);
}

#[tokio::test]
async fn mortgage_row_and_balances() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 300_000);
    must(
        buy(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Some(Coins::from_centi(1_000_000)),
            true,
            Uuid::from_u128(12),
            false,
            scene.now,
        )
        .await,
    );
    let purse = must(wallet(&mut scene.mem, scene.buyer).await);
    assert_eq!(purse.balance, 0);
    let rows = must(mortgages(&mut scene.mem, scene.buyer).await);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].principal, 700_000);
    assert_eq!(rows[0].balance, 700_000);
    assert_eq!(rows[0].status, "active");
    assert!(rows[0].payment_per_day > 0);
    let mint = scene
        .mem
        .balances
        .get(&LedgerAccount::Mint.to_string())
        .copied()
        .unwrap_or(0);
    let burn = scene
        .mem
        .balances
        .get(&LedgerAccount::Burn.to_string())
        .copied()
        .unwrap_or(0);
    // Funded 300_000 (mint -300_000) then disbursed 700_000 (mint -700_000).
    assert_eq!(mint, -1_000_000);
    assert_eq!(burn, 1_000_000);
    assert_eq!(scene.mem.supply(), 0);
}

#[tokio::test]
async fn p2p_sale_has_three_lines_and_pays_the_treasury() {
    let mut scene = scene();
    let seller = AccountId::from_uuid(Uuid::from_u128(2));
    scene
        .mem
        .avatars
        .insert(seller, avatar(seller, scene.city_id, 19.05, 47.5));
    scene.mem.fund(scene.buyer, 1_020_000);
    let bought_at = scene.now - TimeDelta::days(40);
    scene.mem.holdings.insert(
        scene.plot_id.clone(),
        holding(
            scene.plot_id.clone(),
            seller,
            scene.city_id,
            Coins::from_centi(1_000_000),
            bought_at,
        ),
    );
    must(
        create_listing(
            &mut scene.mem,
            &scene.pricing,
            seller,
            &scene.plot_id,
            Coins::from_centi(1_000_000),
            scene.now,
        )
        .await,
    );
    let supply_before = scene.mem.supply();
    must(
        buy_listing(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Coins::from_centi(1_000_000),
            Uuid::from_u128(13),
            scene.now,
        )
        .await,
    );
    let sale = scene
        .mem
        .ledger
        .iter()
        .find(|(kind, _)| kind == "plot_p2p")
        .expect("row");
    assert_eq!(sale.1.len(), 3);
    let treasury = scene
        .mem
        .balances
        .get(&LedgerAccount::Treasury(scene.city_id).to_string())
        .copied()
        .unwrap_or(0);
    assert_eq!(treasury, 20_000);
    let seller_cash = must(wallet(&mut scene.mem, seller).await);
    assert_eq!(seller_cash.balance, 1_000_000);
    let buyer_cash = must(wallet(&mut scene.mem, scene.buyer).await);
    assert_eq!(buyer_cash.balance, 0);
    assert_eq!(scene.mem.supply(), supply_before);
    assert_eq!(
        scene
            .mem
            .holdings
            .get(&scene.plot_id)
            .and_then(|row| row.owner),
        Some(scene.buyer)
    );
}

#[tokio::test]
async fn bid_outbid_and_rebid_move_escrow() {
    let mut scene = scene();
    let other = AccountId::from_uuid(Uuid::from_u128(3));
    scene.mem.fund(scene.buyer, 300_000);
    scene.mem.fund(other, 300_000);
    let auction_id = AuctionId::from_uuid(Uuid::from_u128(40));
    scene.mem.auctions.insert(
        auction_id,
        Auction {
            auction_id,
            plot_id: scene.plot_id.clone(),
            city_id: scene.city_id,
            kind: AuctionKind::FireSale,
            min_bid: Coins::from_centi(100_000),
            starts_at: scene.now,
            ends_at: scene.now + TimeDelta::days(1),
            status: AuctionStatus::Open,
            lon: 19.05,
            lat: 47.50,
        },
    );
    let first = must(
        place_bid(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            auction_id,
            Coins::from_centi(100_000),
            Uuid::from_u128(14),
            scene.now,
        )
        .await,
    );
    assert!(first.1.outbid.is_none());
    let second = must(
        place_bid(
            &mut scene.mem,
            &scene.pricing,
            other,
            auction_id,
            Coins::from_centi(101_000),
            Uuid::from_u128(15),
            scene.now,
        )
        .await,
    );
    assert_eq!(
        second.1.outbid.as_ref().map(|row| row.account),
        Some(scene.buyer)
    );
    let third = must(
        place_bid(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            auction_id,
            Coins::from_centi(102_010),
            Uuid::from_u128(16),
            scene.now,
        )
        .await,
    );
    assert_eq!(third.1.outbid.as_ref().map(|row| row.account), Some(other));
    let purse = must(wallet(&mut scene.mem, scene.buyer).await);
    assert_eq!(purse.escrow, 102_010);
    assert_eq!(purse.balance, 300_000 - 102_010);
    let other_purse = must(wallet(&mut scene.mem, other).await);
    assert_eq!(other_purse.escrow, 101_000);
    assert_eq!(other_purse.balance, 300_000 - 101_000);
    let too_low = place_bid(
        &mut scene.mem,
        &scene.pricing,
        other,
        auction_id,
        Coins::from_centi(102_100),
        Uuid::from_u128(17),
        scene.now,
    )
    .await;
    assert!(matches!(too_low, Err(ApiError::BidTooLow)));
}

#[tokio::test]
async fn renting_an_npc_vacancy_pays_the_first_day() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 100_000);
    let before = must(wallet(&mut scene.mem, scene.buyer).await).balance;
    must(
        rent(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            None,
            Uuid::from_u128(18),
            false,
            scene.now,
        )
        .await,
    );
    let rental = must(scene.mem.rental_for_tenant(scene.buyer).await)
        .expect("row")
        .clone();
    assert!(rental.landlord.is_none());
    assert_eq!(rental.status, RentalStatus::Occupied);
    let after = must(wallet(&mut scene.mem, scene.buyer).await).balance;
    assert_eq!(before - after, rental.rent_per_day.centi());
    assert!(rental.rent_per_day.centi() > 0);
    let burn = scene
        .mem
        .balances
        .get(&LedgerAccount::Burn.to_string())
        .copied()
        .unwrap_or(0);
    assert_eq!(burn, rental.rent_per_day.centi());
    let avatar = scene.mem.avatars.get(&scene.buyer).expect("row");
    assert_eq!(avatar.housing, Housing::Renter);
    assert_eq!(avatar.home_plot_id.as_ref(), Some(&scene.plot_id));
}

#[allow(clippy::too_many_lines)] // one scenario per test
#[tokio::test]
async fn insufficient_funds_on_each_spend() {
    let mut scene = scene();
    let plot = scene.plot_id.clone();
    let buyer = scene.buyer;
    let now = scene.now;
    let err = buy(
        &mut scene.mem,
        &scene.pricing,
        buyer,
        &plot,
        Some(Coins::from_centi(1_000_000)),
        false,
        Uuid::from_u128(20),
        false,
        now,
    )
    .await;
    assert!(matches!(
        err,
        Err(ApiError::InsufficientFunds {
            needed: Some(1_000_000)
        })
    ));

    scene.mem.fund(buyer, 100);
    let err = buy(
        &mut scene.mem,
        &scene.pricing,
        buyer,
        &plot,
        Some(Coins::from_centi(1_000_000)),
        true,
        Uuid::from_u128(21),
        false,
        now,
    )
    .await;
    assert!(matches!(
        err,
        Err(ApiError::InsufficientFunds {
            needed: Some(300_000)
        })
    ));

    scene.mem.fund(buyer, 10_000_000);
    must(
        buy(
            &mut scene.mem,
            &scene.pricing,
            buyer,
            &plot,
            Some(Coins::from_centi(1_000_000)),
            false,
            Uuid::from_u128(22),
            false,
            now,
        )
        .await,
    );
    let seller = buyer;
    let poor = AccountId::from_uuid(Uuid::from_u128(9));
    scene
        .mem
        .avatars
        .insert(poor, avatar(poor, scene.city_id, 19.05, 47.5));
    must(
        create_listing(
            &mut scene.mem,
            &scene.pricing,
            seller,
            &plot,
            Coins::from_centi(1_000_000),
            now,
        )
        .await,
    );
    let err = buy_listing(
        &mut scene.mem,
        &scene.pricing,
        poor,
        &plot,
        Coins::from_centi(1_000_000),
        Uuid::from_u128(23),
        now,
    )
    .await;
    assert!(matches!(err, Err(ApiError::InsufficientFunds { .. })));

    scene.mem.mortgages.push(Mortgage {
        mortgage_id: MortgageId::from_uuid(Uuid::from_u128(70)),
        account_id: seller,
        plot_id: plot.clone(),
        principal: Coins::from_centi(2_000_000),
        balance: Coins::from_centi(2_000_000),
        apr: 0.095,
        payment_per_day: Coins::from_centi(1),
        missed_days: 0,
        status: "active".to_owned(),
    });
    scene.mem.fund(poor, 5_000_000);
    let err = buy_listing(
        &mut scene.mem,
        &scene.pricing,
        poor,
        &plot,
        Coins::from_centi(1_000_000),
        Uuid::from_u128(24),
        now,
    )
    .await;
    assert!(matches!(
        err,
        Err(ApiError::InsufficientFunds {
            needed: Some(2_000_000)
        })
    ));
    scene.mem.mortgages.clear();

    let err = place_bid(
        &mut scene.mem,
        &scene.pricing,
        poor,
        AuctionId::from_uuid(Uuid::from_u128(1)),
        Coins::from_centi(1),
        Uuid::from_u128(25),
        now,
    )
    .await;
    assert!(matches!(err, Err(ApiError::NotFound)));
    let auction_id = AuctionId::from_uuid(Uuid::from_u128(41));
    scene.mem.auctions.insert(
        auction_id,
        Auction {
            auction_id,
            plot_id: plot.clone(),
            city_id: scene.city_id,
            kind: AuctionKind::CityAuction,
            min_bid: Coins::from_centi(50_000),
            starts_at: now,
            ends_at: now + TimeDelta::days(1),
            status: AuctionStatus::Open,
            lon: 19.05,
            lat: 47.5,
        },
    );
    scene
        .mem
        .balances
        .insert(LedgerAccount::Player(poor).to_string(), 0);
    let err = place_bid(
        &mut scene.mem,
        &scene.pricing,
        poor,
        auction_id,
        Coins::from_centi(50_000),
        Uuid::from_u128(27),
        now,
    )
    .await;
    assert!(matches!(err, Err(ApiError::InsufficientFunds { .. })));

    let vacant = match PlotId::new("w300") {
        Ok(id) => id,
        Err(error) => panic!("plot: {error}"),
    };
    scene.mem.plots.insert(
        vacant.clone(),
        building(
            vacant.clone(),
            scene.city_id,
            PlotKind::Residential,
            19.052,
            47.502,
            1_000.0,
            true,
        ),
    );
    scene
        .mem
        .balances
        .insert(LedgerAccount::Player(buyer).to_string(), 0);
    let err = rent(
        &mut scene.mem,
        &scene.pricing,
        buyer,
        &vacant,
        None,
        Uuid::from_u128(28),
        false,
        now,
    )
    .await;
    assert!(matches!(err, Err(ApiError::InsufficientFunds { .. })));

    scene.mem.holdings.get_mut(&plot).expect("row").condition = 0.0;
    let err = upgrade(
        &mut scene.mem,
        &scene.pricing,
        buyer,
        &plot,
        Upgrade::Condition,
        Uuid::from_u128(29),
        now,
    )
    .await;
    assert!(matches!(err, Err(ApiError::InsufficientFunds { .. })));
    scene.mem.holdings.get_mut(&plot).expect("row").damage = 0.5;
    let err = repair(
        &mut scene.mem,
        &scene.pricing,
        buyer,
        &plot,
        Uuid::from_u128(30),
        now,
    )
    .await;
    assert!(matches!(err, Err(ApiError::InsufficientFunds { .. })));
    let err = deposit(
        &mut scene.mem,
        &scene.pricing,
        buyer,
        Coins::from_centi(10),
        Uuid::from_u128(31),
    )
    .await;
    assert!(matches!(err, Err(ApiError::InsufficientFunds { .. })));
    let err = withdraw(
        &mut scene.mem,
        &scene.pricing,
        buyer,
        Coins::from_centi(10),
        Uuid::from_u128(32),
    )
    .await;
    assert!(matches!(err, Err(ApiError::InsufficientFunds { .. })));
}

#[tokio::test]
async fn replaying_buy_does_not_charge_twice() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 2_000_000);
    let idem = Uuid::from_u128(33);
    must(
        buy(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Some(Coins::from_centi(1_000_000)),
            false,
            idem,
            false,
            scene.now,
        )
        .await,
    );
    let once = must(wallet(&mut scene.mem, scene.buyer).await).balance;
    must(
        buy(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Some(Coins::from_centi(1_000_000)),
            false,
            idem,
            false,
            scene.now,
        )
        .await,
    );
    let twice = must(wallet(&mut scene.mem, scene.buyer).await).balance;
    assert_eq!(once, twice);
    assert_eq!(once, 1_000_000);
    assert_eq!(scene.mem.ledger.len(), 1);
    assert_eq!(scene.mem.holdings.len(), 1);
}

#[tokio::test]
async fn sell_back_of_a_home_needs_confirmation() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 1_000_000);
    must(
        buy(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Some(Coins::from_centi(1_000_000)),
            false,
            Uuid::from_u128(34),
            true,
            scene.now,
        )
        .await,
    );
    let err = sell_back(
        &mut scene.mem,
        &scene.pricing,
        scene.buyer,
        &scene.plot_id,
        false,
        Uuid::from_u128(35),
        scene.now,
    )
    .await;
    assert!(matches!(err, Err(ApiError::WouldBeHomeless)));
    must(
        sell_back(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            true,
            Uuid::from_u128(36),
            scene.now,
        )
        .await,
    );
    let avatar = scene.mem.avatars.get(&scene.buyer).expect("row");
    assert_eq!(avatar.housing, Housing::Homeless);
    assert!(avatar.home_plot_id.is_none());
}

#[tokio::test]
async fn floor_upgrade_requires_buildable_and_a_cap() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 5_000_000);
    must(
        buy(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Some(Coins::from_centi(1_000_000)),
            false,
            Uuid::from_u128(37),
            false,
            scene.now,
        )
        .await,
    );
    scene
        .mem
        .plots
        .get_mut(&scene.plot_id)
        .expect("row")
        .buildable = false;
    let err = upgrade(
        &mut scene.mem,
        &scene.pricing,
        scene.buyer,
        &scene.plot_id,
        Upgrade::Floor,
        Uuid::from_u128(38),
        scene.now,
    )
    .await;
    assert!(matches!(err, Err(ApiError::NotBuildable)));
    scene
        .mem
        .plots
        .get_mut(&scene.plot_id)
        .expect("row")
        .buildable = true;
    must(
        upgrade(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Upgrade::Floor,
            Uuid::from_u128(39),
            scene.now,
        )
        .await,
    );
    scene
        .mem
        .holdings
        .get_mut(&scene.plot_id)
        .expect("row")
        .floors_added = 3;
    let err = upgrade(
        &mut scene.mem,
        &scene.pricing,
        scene.buyer,
        &scene.plot_id,
        Upgrade::Floor,
        Uuid::from_u128(42),
        scene.now,
    )
    .await;
    assert!(matches!(err, Err(ApiError::Validation { field }) if field == "floors_added"));
}

#[tokio::test]
async fn frozen_plots_reject_mutations() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 5_000_000);
    must(
        buy(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Some(Coins::from_centi(1_000_000)),
            false,
            Uuid::from_u128(43),
            false,
            scene.now,
        )
        .await,
    );
    scene
        .mem
        .holdings
        .get_mut(&scene.plot_id)
        .expect("row")
        .frozen = true;
    assert!(matches!(
        sell_back(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            true,
            Uuid::from_u128(44),
            scene.now
        )
        .await,
        Err(ApiError::PlotFrozen)
    ));
    assert!(matches!(
        create_listing(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Coins::from_centi(1_000_000),
            scene.now
        )
        .await,
        Err(ApiError::PlotFrozen)
    ));
    assert!(matches!(
        upgrade(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Upgrade::Condition,
            Uuid::from_u128(45),
            scene.now
        )
        .await,
        Err(ApiError::PlotFrozen)
    ));
    assert!(matches!(
        repair(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Uuid::from_u128(46),
            scene.now
        )
        .await,
        Err(ApiError::PlotFrozen)
    ));
    assert!(matches!(
        insure(&mut scene.mem, scene.buyer, &scene.plot_id, true).await,
        Err(ApiError::PlotFrozen)
    ));
    assert!(matches!(
        list_units(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Coins::from_centi(1_000),
            Some(1),
            scene.now
        )
        .await,
        Err(ApiError::PlotFrozen)
    ));
}

#[tokio::test]
async fn search_clusters_when_the_bbox_is_wide_and_lists_units_when_close() {
    let mut scene = scene();
    let wide_hits = must(
        search(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            wide(),
            None,
            None,
            false,
            scene.now,
        )
        .await,
    );
    assert!(wide_hits.items.is_none());
    let clusters = wide_hits.clusters.expect("row");
    assert!(clusters.iter().any(|cell| cell.count >= 1));
    let close = must(
        search(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            narrow(),
            None,
            None,
            false,
            scene.now,
        )
        .await,
    );
    assert!(close.clusters.is_none());
    let items = close.items.expect("row");
    assert!(items.iter().any(|item| item.npc && item.unit_no.is_some()));
}

#[tokio::test]
async fn listing_a_unit_respects_the_rent_band() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 2_000_000);
    must(
        buy(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Some(Coins::from_centi(1_000_000)),
            false,
            Uuid::from_u128(47),
            false,
            scene.now,
        )
        .await,
    );
    let err = list_units(
        &mut scene.mem,
        &scene.pricing,
        scene.buyer,
        &scene.plot_id,
        Coins::from_centi(1),
        None,
        scene.now,
    )
    .await;
    assert!(matches!(err, Err(ApiError::Validation { field }) if field == "rent_per_day"));
    let unit = unit_rent_of(1_000_000, 1_000.0);
    let listed = must(
        list_units(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            unit,
            Some(1),
            scene.now,
        )
        .await,
    );
    assert_eq!(listed.0.rental_ids.len(), 1);
}

#[allow(clippy::too_many_lines)] // one scenario per test
#[tokio::test]
async fn fresh_player_can_search_rent_buy_list_and_bid() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 5_000_000);
    let found = must(
        search(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            narrow(),
            None,
            None,
            false,
            scene.now,
        )
        .await,
    );
    assert!(found.items.expect("row").iter().any(|item| item.npc));
    let before = must(wallet(&mut scene.mem, scene.buyer).await).balance;
    must(
        rent(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            None,
            Uuid::from_u128(48),
            false,
            scene.now,
        )
        .await,
    );
    let after_rent = must(wallet(&mut scene.mem, scene.buyer).await).balance;
    assert!(after_rent < before);
    let home = match PlotId::new("w200") {
        Ok(id) => id,
        Err(err) => panic!("plot: {err}"),
    };
    scene.mem.plots.insert(
        home.clone(),
        building(
            home.clone(),
            scene.city_id,
            PlotKind::Residential,
            19.051,
            47.501,
            40.0,
            true,
        ),
    );
    must(
        buy(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &home,
            Some(Coins::from_centi(1_000_000)),
            true,
            Uuid::from_u128(49),
            false,
            scene.now,
        )
        .await,
    );
    let rows = must(mortgages(&mut scene.mem, scene.buyer).await);
    assert_eq!(rows.len(), 1);
    let listed = must(
        list_units(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &home,
            unit_rent_of(1_000_000, 40.0),
            Some(1),
            scene.now,
        )
        .await,
    );
    assert_eq!(listed.0.rental_ids.len(), 1);
    let auction_id = AuctionId::from_uuid(Uuid::from_u128(50));
    scene.mem.auctions.insert(
        auction_id,
        Auction {
            auction_id,
            plot_id: home.clone(),
            city_id: scene.city_id,
            kind: AuctionKind::FireSale,
            min_bid: Coins::from_centi(10_000),
            starts_at: scene.now,
            ends_at: scene.now + TimeDelta::days(2),
            status: AuctionStatus::Open,
            lon: 19.051,
            lat: 47.501,
        },
    );
    let bid = must(
        place_bid(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            auction_id,
            Coins::from_centi(10_000),
            Uuid::from_u128(51),
            scene.now,
        )
        .await,
    );
    assert_eq!(bid.0.my_bid, 10_000);
    let open = must(auctions(&mut scene.mem, narrow()).await);
    assert!(open.iter().any(|row| row.top_bid == Some(10_000)));
    let owned = must(holdings(&mut scene.mem, &scene.pricing, scene.buyer, scene.now).await);
    assert!(owned.iter().any(|row| row.plot_id == "w200"));
    let mine = must(my_rentals(&mut scene.mem, scene.buyer).await);
    assert!(mine.as_tenant.is_some());
    assert_eq!(mine.as_landlord.len(), 1);
}

#[tokio::test]
async fn deposit_moves_coins_without_changing_supply() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 1_000);
    let before = scene.mem.supply();
    let purse = must(
        deposit(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            Coins::from_centi(400),
            Uuid::from_u128(52),
        )
        .await,
    );
    assert_eq!(purse.balance, 600);
    assert_eq!(purse.deposit, 400);
    assert_eq!(scene.mem.supply(), before);
    let back = must(
        withdraw(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            Coins::from_centi(150),
            Uuid::from_u128(53),
        )
        .await,
    );
    assert_eq!(back.balance, 750);
    assert_eq!(back.deposit, 250);
    assert_eq!(scene.mem.supply(), before);
}

#[tokio::test]
async fn civic_quote_is_a_public_building() {
    let mut scene = scene();
    scene.mem.plots.get_mut(&scene.plot_id).expect("row").kind = PlotKind::Civic;
    let err = quote(&mut scene.mem, &scene.pricing, &scene.plot_id, scene.now).await;
    assert!(matches!(err, Err(ApiError::PublicBuilding)));
    let pins = must(
        buyable(
            &mut scene.mem,
            &scene.pricing,
            narrow(),
            Some(Coins::from_centi(5_000_000)),
            scene.now,
        )
        .await,
    );
    assert!(pins.iter().all(|row| row.kind != "civic"));
}

#[tokio::test]
async fn onboarding_buy_skips_the_city_check_and_sets_home() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 1_000_000);
    scene
        .mem
        .avatars
        .get_mut(&scene.buyer)
        .expect("row")
        .city_id = CityId::new(1);
    must(
        buy(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            None,
            false,
            Uuid::from_u128(54),
            true,
            scene.now,
        )
        .await,
    );
    let avatar = scene.mem.avatars.get(&scene.buyer).expect("row");
    assert_eq!(avatar.housing, Housing::Owner);
    assert_eq!(avatar.home_plot_id.as_ref(), Some(&scene.plot_id));
}

#[tokio::test]
async fn rent_from_another_city_is_rejected_unless_onboarding() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 100_000);
    scene
        .mem
        .avatars
        .get_mut(&scene.buyer)
        .expect("row")
        .city_id = CityId::new(9);
    let err = rent(
        &mut scene.mem,
        &scene.pricing,
        scene.buyer,
        &scene.plot_id,
        None,
        Uuid::from_u128(55),
        false,
        scene.now,
    )
    .await;
    assert!(matches!(err, Err(ApiError::NotInCity)));
    must(
        rent(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            None,
            Uuid::from_u128(56),
            true,
            scene.now,
        )
        .await,
    );
}

#[tokio::test]
async fn price_changed_when_the_quote_exceeds_max_price() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 5_000_000);
    let err = buy(
        &mut scene.mem,
        &scene.pricing,
        scene.buyer,
        &scene.plot_id,
        Some(Coins::from_centi(10)),
        false,
        Uuid::from_u128(57),
        false,
        scene.now,
    )
    .await;
    assert!(matches!(err, Err(ApiError::PriceChanged)));
}

#[tokio::test]
async fn insured_repair_does_not_burn_coins() {
    let mut scene = scene();
    scene.mem.fund(scene.buyer, 2_000_000);
    must(
        buy(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Some(Coins::from_centi(1_000_000)),
            false,
            Uuid::from_u128(58),
            false,
            scene.now,
        )
        .await,
    );
    must(insure(&mut scene.mem, scene.buyer, &scene.plot_id, true).await);
    scene
        .mem
        .holdings
        .get_mut(&scene.plot_id)
        .expect("row")
        .damage = 0.4;
    let before = must(wallet(&mut scene.mem, scene.buyer).await).balance;
    must(
        repair(
            &mut scene.mem,
            &scene.pricing,
            scene.buyer,
            &scene.plot_id,
            Uuid::from_u128(59),
            scene.now,
        )
        .await,
    );
    let after = must(wallet(&mut scene.mem, scene.buyer).await).balance;
    assert_eq!(before, after);
    assert!(
        (scene.mem.holdings.get(&scene.plot_id).expect("row").damage - 0.4).abs() < f64::EPSILON
    );
}

fn unit_rent_of(value_centi: i64, area: f64) -> Coins {
    let building = match rules::building_rent(Coins::from_centi(value_centi), 0.055) {
        Ok(amount) => amount,
        Err(err) => panic!("rent: {err}"),
    };
    match rules::unit_rent(building, area, 2, 60.0) {
        Ok(amount) => amount,
        Err(err) => panic!("unit: {err}"),
    }
}
