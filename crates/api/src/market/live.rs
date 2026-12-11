//! `MarketStore` and `Pricing` on the transaction onboarding already holds.
//!
//! Every statement is a `terra-db` call on the caller's transaction, so the
//! request commits once.

use std::collections::BTreeMap;
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use terra_core::cel::CompiledBundle;
use terra_core::domain::{
    AccountId, AuctionId, CityId, Coins, Housing, LedgerAccount, LedgerKind, MortgageId, PlotId,
    RentalId, RentalStatus,
};
use terra_core::reality::RealitySnapshot;
use uuid::Uuid;

use super::econ;
use super::model::{
    Auction, AvatarSnap, BBox, Bid, CitySnap, ClusterBody, Holding, Listing, Mortgage, PlotSnap,
    Rental,
};
use super::pricing::Pricing;
use super::rules::{self, Rates};
use super::store::MarketStore;
use crate::error::ApiError;
use crate::store::{Tx, holdings};

/// Rows inside one API transaction.
pub(crate) struct LiveStore<'a, 'b> {
    tx: &'a mut Tx<'b>,
    bundle: Arc<CompiledBundle>,
}

impl<'a, 'b> LiveStore<'a, 'b> {
    /// `bundle` supplies city-state defaults the first time a city is touched.
    pub(crate) fn new(tx: &'a mut Tx<'b>, bundle: Arc<CompiledBundle>) -> Self {
        Self { tx, bundle }
    }
}

/// Bundle-backed pricing. Bands come from config; value and APR come from CEL.
pub(crate) struct LivePricing {
    bundle: Arc<CompiledBundle>,
    rates: Rates,
}

impl LivePricing {
    /// Reads numeric levers from `bundle` once.
    #[must_use]
    pub(crate) fn new(bundle: Arc<CompiledBundle>) -> Self {
        let rates = Rates::from_bundle(bundle.bundle());
        Self { bundle, rates }
    }
}

impl Pricing for LivePricing {
    fn rates(&self) -> &Rates {
        &self.rates
    }

    fn npc_condition(&self, plot: &PlotSnap) -> f64 {
        if plot.npc {
            crate::pricing::npc_condition(&plot.plot_id)
        } else {
            plot.condition
        }
    }

    fn value(
        &self,
        plot: &PlotSnap,
        city: &CitySnap,
        reality: &RealitySnapshot,
    ) -> Result<Coins, ApiError> {
        econ::value(&self.bundle, plot, city, reality, Utc::now())
    }

    fn quote(
        &self,
        plot: &PlotSnap,
        city: &CitySnap,
        reality: &RealitySnapshot,
        acquired_at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<super::model::Quote, ApiError> {
        econ::quote(&self.bundle, plot, city, reality, acquired_at, now)
    }

    fn mortgage(
        &self,
        value: Coins,
        reality: &RealitySnapshot,
    ) -> Result<super::model::MortgageOffer, ApiError> {
        econ::mortgage_offer(&self.bundle, value, reality, &self.rates)
    }

    fn repair(&self, value: Coins, damage: f64) -> Result<Coins, ApiError> {
        econ::repair_cost(value, damage, &self.rates)
    }

    fn vacant_units(&self, plot: &PlotSnap, city: &CitySnap, date: NaiveDate) -> u32 {
        match econ::vacant_units(
            &self.bundle,
            plot,
            city,
            &RealitySnapshot::sample(),
            date,
            Utc::now(),
        ) {
            Ok(count) => count,
            Err(err) => {
                tracing::warn!(error = %err, "npc vacancy");
                0
            }
        }
    }

    fn deposit_apr(&self, reality: &RealitySnapshot) -> Result<f64, ApiError> {
        econ::deposit_apr(&self.bundle, reality)
    }
}

use terra_db::api::market as q;
use terra_db::holdings::HoldingUpgrade;
use terra_db::lifecycle::{self, MortgageTreatment, ReleaseOptions, TransferOptions};
use terra_db::{BBox as DbBox, avatars, bank, cities, ledger, reality, registry, rentals};

/// "No limit" for the list queries the market service filters itself.
const NO_LIMIT: i64 = i64::MAX;

fn db_box(bbox: BBox) -> DbBox {
    DbBox::new(bbox.west, bbox.south, bbox.east, bbox.north)
}

#[async_trait::async_trait]
#[allow(clippy::too_many_lines)]
impl MarketStore for LiveStore<'_, '_> {
    async fn plot(&mut self, plot_id: &PlotId) -> Result<Option<PlotSnap>, ApiError> {
        let row = registry::building(self.tx, plot_id).await?;
        Ok(row.map(snap))
    }

    async fn holding(&mut self, plot_id: &PlotId) -> Result<Option<Holding>, ApiError> {
        let row = holdings::get_for_update(self.tx, plot_id).await?;
        Ok(row.map(holding_of))
    }

    async fn city(&mut self, city_id: CityId) -> Result<CitySnap, ApiError> {
        let row = registry::city(self.tx, city_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        self.ensure_city(city_id).await?;
        let state = cities::state(self.tx, city_id).await?;
        Ok(city_snap(row, state))
    }

    async fn reality(&mut self, country: &str) -> Result<RealitySnapshot, ApiError> {
        match reality::latest_snapshot(self.tx, country.trim()).await? {
            Some(row) => serde_json::from_value(row.data).map_err(ApiError::internal),
            None => Ok(RealitySnapshot::sample()),
        }
    }

    async fn avatar(&mut self, account: AccountId) -> Result<Option<AvatarSnap>, ApiError> {
        let row = avatars::get(self.tx, account).await?;
        Ok(row.map(avatar_snap))
    }

    async fn set_home(
        &mut self,
        account: AccountId,
        housing: Housing,
        home: Option<PlotId>,
        at: Option<(f64, f64)>,
    ) -> Result<(), ApiError> {
        avatars::update_housing(self.tx, account, housing, home.as_ref(), at).await?;
        Ok(())
    }

    async fn poi_lonlat(&mut self, poi_id: &str) -> Result<Option<(f64, f64)>, ApiError> {
        Ok(q::poi_lonlat(self.tx, poi_id).await?)
    }

    async fn posted(&mut self, idem: Uuid) -> Result<bool, ApiError> {
        Ok(q::ledger_key_used(self.tx, idem).await?)
    }

    async fn balance(&mut self, account: LedgerAccount) -> Result<Coins, ApiError> {
        Ok(ledger::balance(self.tx, &account).await?)
    }

    async fn post(
        &mut self,
        kind: LedgerKind,
        idem: Uuid,
        city: Option<CityId>,
        plot: Option<&PlotId>,
        meta: Value,
        lines: &[(LedgerAccount, Coins)],
    ) -> Result<bool, ApiError> {
        let posted =
            ledger::post_ex(self.tx, kind, Some(idem), None, city, plot, &meta, lines).await?;
        Ok(posted.inserted)
    }

    async fn insert_holding(
        &mut self,
        plot: &PlotSnap,
        owner: AccountId,
        price: Coins,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        holdings::insert_from_registry(self.tx, &plot.plot_id, owner, price, now).await?;
        let upgrade = HoldingUpgrade {
            condition: Some(as_f32(plot.condition)),
            ..HoldingUpgrade::default()
        };
        holdings::upgrade(self.tx, &plot.plot_id, &upgrade).await?;
        Ok(())
    }

    async fn release_plot(
        &mut self,
        plot_id: &PlotId,
        now: DateTime<Utc>,
    ) -> Result<Vec<AccountId>, ApiError> {
        let opts = ReleaseOptions {
            at: now,
            force_frozen: false,
            mortgages: MortgageTreatment::Forgive,
            reason: "sell_back",
            notify_owner: false,
        };
        let released = lifecycle::release_plot(self.tx, plot_id, &opts).await?;
        Ok(released
            .footprint
            .rentals_ended
            .iter()
            .filter_map(|ended| ended.tenant)
            .collect())
    }

    async fn transfer_plot(
        &mut self,
        plot_id: &PlotId,
        _seller: AccountId,
        buyer: AccountId,
        price: Coins,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        let meta = serde_json::json!({});
        let opts = TransferOptions {
            at: now,
            payment: Coins::ZERO,
            mortgages: MortgageTreatment::Forgive,
            meta: &meta,
            idem: None,
            reason: "p2p_sale",
        };
        // The transfer closes the seller's businesses: they do not follow the plot.
        lifecycle::transfer_plot(self.tx, plot_id, buyer, &opts).await?;
        q::set_acquired_price(self.tx, plot_id.as_str(), price.centi()).await?;
        Ok(())
    }

    async fn set_insured(&mut self, plot_id: &PlotId, on: bool) -> Result<(), ApiError> {
        holdings::set_insured(self.tx, plot_id, on).await?;
        Ok(())
    }

    async fn set_condition(&mut self, plot_id: &PlotId, condition: f64) -> Result<(), ApiError> {
        let upgrade = HoldingUpgrade {
            condition: Some(as_f32(condition)),
            ..HoldingUpgrade::default()
        };
        holdings::upgrade(self.tx, plot_id, &upgrade).await?;
        Ok(())
    }

    async fn add_floor(&mut self, plot_id: &PlotId) -> Result<(), ApiError> {
        let held = holdings::get_for_update(self.tx, plot_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let upgrade = HoldingUpgrade {
            floors_added: Some(held.floors_added.saturating_add(1)),
            ..HoldingUpgrade::default()
        };
        holdings::upgrade(self.tx, plot_id, &upgrade).await?;
        Ok(())
    }

    async fn set_style(&mut self, plot_id: &PlotId, style: Value) -> Result<(), ApiError> {
        let upgrade = HoldingUpgrade {
            style: Some(style),
            ..HoldingUpgrade::default()
        };
        holdings::upgrade(self.tx, plot_id, &upgrade).await?;
        Ok(())
    }

    async fn set_damage(&mut self, plot_id: &PlotId, damage: f64) -> Result<(), ApiError> {
        let upgrade = HoldingUpgrade {
            damage: Some(as_f32(damage)),
            ..HoldingUpgrade::default()
        };
        holdings::upgrade(self.tx, plot_id, &upgrade).await?;
        Ok(())
    }

    async fn listing(&mut self, plot_id: &PlotId) -> Result<Option<Listing>, ApiError> {
        let row = terra_db::market::listing(self.tx, plot_id).await?;
        Ok(row.map(|row| Listing {
            plot_id: row.plot_id,
            seller: row.seller,
            ask_price: row.ask_price,
        }))
    }

    async fn insert_listing(
        &mut self,
        plot_id: &PlotId,
        seller: AccountId,
        ask: Coins,
    ) -> Result<(), ApiError> {
        terra_db::market::create_listing(self.tx, plot_id, seller, ask).await?;
        Ok(())
    }

    async fn delete_listing(&mut self, plot_id: &PlotId) -> Result<(), ApiError> {
        Ok(terra_db::market::delete_listing(self.tx, plot_id).await?)
    }

    async fn auction(&mut self, id: AuctionId) -> Result<Option<Auction>, ApiError> {
        let Some(row) = terra_db::market::get_for_update(self.tx, id).await? else {
            return Ok(None);
        };
        // The auction needs its building's centroid; no building, no auction.
        let Some(building) = registry::building(self.tx, &row.plot_id).await? else {
            return Ok(None);
        };
        Ok(Some(auction_of(row, building.lon, building.lat)))
    }

    async fn open_auction(&mut self, plot_id: &PlotId) -> Result<Option<Auction>, ApiError> {
        let row = terra_db::market::open_for_plot(self.tx, plot_id).await?;
        Ok(row.map(|open| auction_of(open.auction, open.lon, open.lat)))
    }

    async fn auctions_in_bbox(&mut self, bbox: BBox) -> Result<Vec<Auction>, ApiError> {
        let rows = terra_db::market::open_in_bbox(self.tx, db_box(bbox), NO_LIMIT).await?;
        Ok(rows
            .into_iter()
            .map(|open| auction_of(open.auction, open.lon, open.lat))
            .collect())
    }

    async fn bids(&mut self, auction: AuctionId) -> Result<Vec<Bid>, ApiError> {
        let rows = terra_db::market::top_bids(self.tx, auction, NO_LIMIT).await?;
        Ok(rows.iter().map(bid_of).collect())
    }

    async fn upsert_bid(
        &mut self,
        auction: AuctionId,
        bidder: AccountId,
        amount: Coins,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        // Locks the auction row, the same lock the tick takes to settle.
        terra_db::market::upsert_bid(self.tx, auction, bidder, amount, now).await?;
        Ok(())
    }

    async fn rentals_for_plot(&mut self, plot_id: &PlotId) -> Result<Vec<Rental>, ApiError> {
        let rows = rentals::units_for_plot(self.tx, plot_id).await?;
        self.with_centroids(rows).await
    }

    async fn rental(&mut self, id: RentalId) -> Result<Option<Rental>, ApiError> {
        let Some(row) = rentals::get(self.tx, id).await? else {
            return Ok(None);
        };
        Ok(self.with_centroids(vec![row]).await?.pop())
    }

    async fn rental_for_tenant(&mut self, account: AccountId) -> Result<Option<Rental>, ApiError> {
        let rows = rentals::by_tenant(self.tx, account).await?;
        let occupied: Vec<_> = rows
            .into_iter()
            .filter(|row| row.status == RentalStatus::Occupied)
            .take(1)
            .collect();
        Ok(self.with_centroids(occupied).await?.pop())
    }

    async fn insert_rental(&mut self, rental: Rental) -> Result<(), ApiError> {
        let occupied = rental.status == RentalStatus::Occupied;
        rentals::create(
            self.tx,
            rental.rental_id,
            &rental.plot_id,
            rental.city_id,
            rental.landlord,
            rental.rent_per_day,
            as_f32(rental.area_m2),
            rental.unit_no,
            RentalStatus::Listed,
        )
        .await?;
        if occupied {
            rentals::occupy(
                self.tx,
                rental.rental_id,
                rental.tenant,
                rental.tenant_npc,
                Utc::now(),
            )
            .await?;
        }
        Ok(())
    }

    async fn occupy_rental(
        &mut self,
        id: RentalId,
        tenant: AccountId,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        rentals::occupy(self.tx, id, Some(tenant), false, now).await?;
        Ok(())
    }

    async fn end_rental(&mut self, id: RentalId, now: DateTime<Utc>) -> Result<(), ApiError> {
        rentals::end(self.tx, id, now).await?;
        Ok(())
    }

    async fn delete_rental(&mut self, id: RentalId) -> Result<(), ApiError> {
        touched(q::delete_listed_rental(self.tx, id.as_uuid()).await?)
    }

    async fn listed_in_bbox(
        &mut self,
        bbox: BBox,
        max_rent: Option<Coins>,
        min_area: Option<f64>,
    ) -> Result<Vec<Rental>, ApiError> {
        let rows = rentals::listed_in_bbox(
            self.tx,
            db_box(bbox),
            min_area.map(as_f32),
            max_rent,
            NO_LIMIT,
        )
        .await?;
        Ok(rows
            .into_iter()
            .map(|listed| rental_of(listed.rental, listed.lon, listed.lat))
            .collect())
    }

    async fn clusters_in_bbox(
        &mut self,
        bbox: BBox,
        grid_deg: f64,
        max_rent: Option<Coins>,
        min_area: Option<f64>,
    ) -> Result<Vec<ClusterBody>, ApiError> {
        let rows = rentals::cluster_in_bbox(
            self.tx,
            db_box(bbox),
            grid_deg,
            min_area.map(as_f32),
            max_rent,
        )
        .await?;
        rows.into_iter().map(cluster_of).collect()
    }

    async fn npc_residential(&mut self, bbox: BBox, limit: i64) -> Result<Vec<PlotSnap>, ApiError> {
        self.buildings(bbox, limit, true).await
    }

    async fn buyable_plots(&mut self, bbox: BBox, limit: i64) -> Result<Vec<PlotSnap>, ApiError> {
        self.buildings(bbox, limit, false).await
    }

    async fn insert_mortgage(&mut self, mortgage: Mortgage) -> Result<(), ApiError> {
        bank::create_mortgage(
            self.tx,
            mortgage.mortgage_id,
            mortgage.account_id,
            &mortgage.plot_id,
            mortgage.principal,
            mortgage.balance,
            mortgage.apr,
            mortgage.payment_per_day,
        )
        .await?;
        Ok(())
    }

    async fn mortgages_for(&mut self, account: AccountId) -> Result<Vec<Mortgage>, ApiError> {
        let rows = bank::mortgages_for(self.tx, account).await?;
        Ok(rows.into_iter().map(mortgage_of).collect())
    }

    async fn repay_mortgage(&mut self, id: MortgageId) -> Result<(), ApiError> {
        if bank::repay_in_full(self.tx, id).await? {
            Ok(())
        } else {
            Err(ApiError::NotFound)
        }
    }

    async fn deposit_apr(&mut self, account: AccountId) -> Result<Option<f64>, ApiError> {
        Ok(bank::get_deposit(self.tx, account)
            .await?
            .map(|deposit| deposit.apr))
    }

    async fn set_deposit(
        &mut self,
        account: AccountId,
        amount: Coins,
        apr: f64,
    ) -> Result<(), ApiError> {
        bank::upsert_deposit(self.tx, account, amount, apr).await?;
        Ok(())
    }

    async fn holdings_for(&mut self, account: AccountId) -> Result<Vec<Holding>, ApiError> {
        let rows = holdings::by_owner(self.tx, account).await?;
        Ok(rows.into_iter().map(holding_of).collect())
    }

    async fn landlord_rentals(&mut self, account: AccountId) -> Result<Vec<Rental>, ApiError> {
        let rows = rentals::mine_as_landlord(self.tx, account).await?;
        let rows = rows.into_iter().map(|row| row.rental).collect();
        self.with_centroids(rows).await
    }

    async fn display_name(&mut self, account: AccountId) -> Result<Option<String>, ApiError> {
        let names = terra_db::accounts::display_names(self.tx, &[account]).await?;
        Ok(names.into_iter().next().map(|(_, name)| name))
    }
}

impl LiveStore<'_, '_> {
    async fn ensure_city(&mut self, city_id: CityId) -> Result<(), ApiError> {
        let defaults = crate::civic::city_defaults(self.bundle.bundle());
        cities::ensure_state(self.tx, city_id, &defaults).await?;
        Ok(())
    }

    async fn buildings(
        &mut self,
        bbox: BBox,
        limit: i64,
        residential: bool,
    ) -> Result<Vec<PlotSnap>, ApiError> {
        let rows =
            terra_db::market::buyable_in_bbox(self.tx, db_box(bbox), residential, limit).await?;
        Ok(rows.into_iter().map(snap).collect())
    }

    /// Joins each unit with its building's centroid, `(0, 0)` when the
    /// registry has no such building.
    async fn with_centroids(
        &mut self,
        rows: Vec<rentals::Rental>,
    ) -> Result<Vec<Rental>, ApiError> {
        let mut seen: BTreeMap<PlotId, (f64, f64)> = BTreeMap::new();
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let at = if let Some(at) = seen.get(&row.plot_id) {
                *at
            } else {
                let at = registry::building(self.tx, &row.plot_id)
                    .await?
                    .map_or((0.0, 0.0), |building| (building.lon, building.lat));
                seen.insert(row.plot_id.clone(), at);
                at
            };
            out.push(rental_of(row, at.0, at.1));
        }
        Ok(out)
    }
}

fn snap(row: registry::Building) -> PlotSnap {
    PlotSnap {
        plot_id: row.plot_id,
        city_id: row.city_id,
        kind: row.kind,
        area_m2: f64::from(row.area_m2),
        height_m: row.height_m.map_or(0.0, f64::from),
        levels: i32::from(row.levels.unwrap_or(1).max(1)),
        condition: 1.0,
        damage: 0.0,
        floors_added: 0,
        quality_level: 0,
        slope_deg: row.slope_deg.map_or(0.0, f64::from),
        distance_to_center_km: 0.0,
        buildable: row.buildable.unwrap_or(false),
        civic_kind: row.civic_kind.map(|kind| kind.to_string()),
        category: row.category.map(|category| category.to_string()),
        lon: row.lon,
        lat: row.lat,
        address: row.address,
        npc: true,
    }
}

fn holding_of(row: holdings::Holding) -> Holding {
    Holding {
        plot_id: row.plot_id,
        owner: row.owner,
        status: row.status,
        city_id: row.city_id,
        acquired_at: row.acquired_at,
        acquired_price: row.acquired_price,
        condition: f64::from(row.condition),
        damage: f64::from(row.damage),
        floors_added: i32::from(row.floors_added),
        quality_level: i32::from(row.quality_level),
        style: row.style,
        insured: row.insured,
        tax_arrears: row.tax_arrears,
        arrears_since: row.arrears_since,
        frozen: row.frozen,
    }
}

fn city_snap(row: registry::City, state: Option<cities::CityState>) -> CitySnap {
    let (members, price_index, wage_index, vacancy_rate, property_tax_rate, sales_tax_rate) = state
        .map_or((0, 1.0, 1.0, 0.05, 0.0, 0.0), |state| {
            (
                state.members,
                state.price_index,
                state.wage_index,
                state.vacancy_rate,
                state.property_tax_rate,
                state.sales_tax_rate,
            )
        });
    CitySnap {
        city_id: row.city_id,
        country: row.country,
        tz: row.tz,
        population: rules::effective_population(row.population, row.area_km2),
        area_km2: row.area_km2,
        members: i64::from(members),
        price_index,
        wage_index,
        vacancy_rate,
        property_tax_rate,
        sales_tax_rate,
        center_lon: row.lon,
        center_lat: row.lat,
    }
}

fn avatar_snap(row: avatars::Avatar) -> AvatarSnap {
    AvatarSnap {
        account_id: row.account_id,
        city_id: row.city_id,
        lon: row.lon,
        lat: row.lat,
        home_plot_id: row.home_plot_id,
        housing: row.housing,
        workplace_poi_id: row.workplace_poi_id.map(|poi| poi.to_string()),
    }
}

fn auction_of(row: terra_db::market::Auction, lon: f64, lat: f64) -> Auction {
    Auction {
        auction_id: row.auction_id,
        plot_id: row.plot_id,
        city_id: row.city_id,
        kind: row.kind,
        min_bid: row.min_bid,
        starts_at: row.starts_at,
        ends_at: row.ends_at,
        status: row.status,
        lon,
        lat,
    }
}

fn bid_of(row: &terra_db::market::Bid) -> Bid {
    Bid {
        bidder: row.bidder,
        amount: row.amount,
        placed_at: row.placed_at,
    }
}

fn rental_of(row: rentals::Rental, lon: f64, lat: f64) -> Rental {
    Rental {
        rental_id: row.rental_id,
        plot_id: row.plot_id,
        city_id: row.city_id,
        landlord: row.landlord,
        tenant: row.tenant,
        tenant_npc: row.tenant_npc,
        unit_no: row.unit_no,
        rent_per_day: row.rent_per_day,
        area_m2: f64::from(row.area_m2),
        status: row.status,
        failed_days: row.failed_days,
        lon,
        lat,
    }
}

fn cluster_of(row: rentals::RentalCluster) -> Result<ClusterBody, ApiError> {
    let count = u32::try_from(row.count).map_err(ApiError::internal)?;
    Ok(ClusterBody {
        lon: row.lon,
        lat: row.lat,
        count,
        min_rent: row.min_rent.centi(),
        max_rent: row.max_rent.centi(),
    })
}

fn mortgage_of(row: bank::Mortgage) -> Mortgage {
    Mortgage {
        mortgage_id: row.mortgage_id,
        account_id: row.account_id,
        plot_id: row.plot_id,
        principal: row.principal,
        balance: row.balance,
        apr: row.apr,
        payment_per_day: row.payment_per_day,
        missed_days: row.missed_days,
        status: row.status,
    }
}

fn touched(rows: u64) -> Result<(), ApiError> {
    if rows == 0 {
        Err(ApiError::NotFound)
    } else {
        Ok(())
    }
}

fn as_f32(value: f64) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    #[allow(clippy::cast_possible_truncation)]
    {
        value as f32
    }
}
