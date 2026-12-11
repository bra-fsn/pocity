//! Prices the handlers apply.
//!
//! The default methods implement the published arithmetic from [`Rates`].
//! The live adapter overrides `value`, `quote`, `mortgage`, `repair`,
//! `vacant_units`, and `deposit_apr` so those come from `terra-core::economy`.

use chrono::{DateTime, NaiveDate, Utc};

use terra_core::domain::Coins;
use terra_core::reality::RealitySnapshot;

use super::model::{CitySnap, MortgageOffer, PlotSnap, Quote};
use super::rules::{self, Rates};
use crate::error::ApiError;

/// Quote and band checks.
pub trait Pricing: Send + Sync {
    /// Bundle numbers used by the default methods.
    fn rates(&self) -> &Rates;

    /// Market value of one building.
    ///
    /// # Errors
    ///
    /// [`ApiError::Internal`](crate::error::ApiError::Internal) when the
    /// value formula fails.
    fn value(
        &self,
        plot: &PlotSnap,
        city: &CitySnap,
        reality: &RealitySnapshot,
    ) -> Result<Coins, ApiError>;

    /// Buy, sell-back, and whole-building rent.
    ///
    /// # Errors
    ///
    /// [`ApiError::Internal`](crate::error::ApiError::Internal) when a
    /// scaled price overflows.
    fn quote(
        &self,
        plot: &PlotSnap,
        city: &CitySnap,
        reality: &RealitySnapshot,
        acquired_at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<Quote, ApiError> {
        let value = self.value(plot, city, reality)?;
        let rates = self.rates();
        Ok(Quote {
            buy: money(rules::buy_price(value, rates.sell_at))?,
            sell_back: money(rules::sell_back_price(value, acquired_at, now, rates))?,
            rent_per_day: money(rules::building_rent(value, rates.rent_yield_per_year))?,
        })
    }

    /// Condition a building has when a player takes it over from the NPC
    /// market. The live quote prices the NPC building at this condition, so
    /// the new holding must start there or the buyer gains value for free.
    fn npc_condition(&self, plot: &PlotSnap) -> f64 {
        plot.condition
    }

    /// Loan offered against `value`.
    ///
    /// # Errors
    ///
    /// [`ApiError::Internal`](crate::error::ApiError::Internal) when the
    /// annuity overflows.
    fn mortgage(
        &self,
        value: Coins,
        _reality: &RealitySnapshot,
    ) -> Result<MortgageOffer, ApiError> {
        let rates = self.rates();
        let principal = money(rules::mortgage_principal(value, rates.ltv))?;
        Ok(MortgageOffer {
            max_principal: principal,
            apr: rates.mortgage_apr,
            payment_per_day: money(rules::annuity_per_day(
                principal,
                rates.mortgage_apr,
                rates.term_days,
            ))?,
        })
    }

    /// Uninsured repair cost. Insured repairs return zero; the tick does them.
    ///
    /// # Errors
    ///
    /// [`ApiError::Internal`](crate::error::ApiError::Internal) when the
    /// cost overflows.
    fn repair(&self, value: Coins, damage: f64) -> Result<Coins, ApiError> {
        money(rules::repair_cost(
            value,
            damage,
            self.rates().repair_cost_ratio,
        ))
    }

    /// Flats in the building.
    fn units(&self, plot: &PlotSnap) -> u32 {
        rules::units_in_building(plot.area_m2, plot.levels, self.rates().unit_area_m2)
    }

    /// Rent of one flat.
    ///
    /// # Errors
    ///
    /// [`ApiError::Internal`](crate::error::ApiError::Internal) when the
    /// rent overflows.
    fn unit_rent(&self, building_rent: Coins, plot: &PlotSnap) -> Result<Coins, ApiError> {
        money(rules::unit_rent(
            building_rent,
            plot.area_m2,
            plot.levels,
            self.rates().unit_area_m2,
        ))
    }

    /// Configured flat size, in square metres.
    fn unit_area(&self) -> f64 {
        self.rates().unit_area_m2
    }

    /// NPC flats offered on `date`.
    fn vacant_units(&self, plot: &PlotSnap, city: &CitySnap, date: NaiveDate) -> u32 {
        let units = self.units(plot);
        rules::npc_vacant_units(plot.plot_id.as_str(), units, city.vacancy_rate, date)
    }

    /// True when a P2P ask is inside the value band.
    ///
    /// # Errors
    ///
    /// [`ApiError::Internal`](crate::error::ApiError::Internal) when the
    /// band overflows.
    fn ask_allowed(&self, ask: Coins, value: Coins) -> Result<bool, ApiError> {
        rules::in_band(ask, value, self.rates().p2p_band).map_err(ApiError::internal)
    }

    /// True when a listed unit rent is inside the rental band.
    ///
    /// # Errors
    ///
    /// [`ApiError::Internal`](crate::error::ApiError::Internal) when the
    /// band overflows.
    fn rent_allowed(&self, asked: Coins, market_unit: Coins) -> Result<bool, ApiError> {
        rules::in_band(asked, market_unit, self.rates().rental_band).map_err(ApiError::internal)
    }

    /// Transfer tax on a P2P price.
    ///
    /// # Errors
    ///
    /// [`ApiError::Internal`](crate::error::ApiError::Internal) when the
    /// tax overflows.
    fn transfer_tax(&self, price: Coins) -> Result<Coins, ApiError> {
        money(rules::transfer_tax(price, self.rates().transfer_tax))
    }

    /// True when `amount` meets the auction floor and the increment rule.
    ///
    /// # Errors
    ///
    /// [`ApiError::Internal`](crate::error::ApiError::Internal) when the
    /// increment overflows.
    fn bid_allowed(
        &self,
        amount: Coins,
        top: Option<Coins>,
        min_bid: Coins,
    ) -> Result<bool, ApiError> {
        let rates = self.rates();
        let floor =
            rules::minimum_bid(top, min_bid, rates.min_increment_ratio, rates.min_increment)
                .map_err(ApiError::internal)?;
        Ok(amount >= floor)
    }

    /// Cost to restore condition to 1.
    ///
    /// # Errors
    ///
    /// [`ApiError::Internal`](crate::error::ApiError::Internal) when the
    /// cost overflows.
    fn condition_cost(&self, value: Coins, condition: f64) -> Result<Coins, ApiError> {
        money(rules::condition_cost(
            value,
            condition,
            self.rates().condition_cost_ratio,
        ))
    }

    /// Cost of one extra floor.
    ///
    /// # Errors
    ///
    /// [`ApiError::Internal`](crate::error::ApiError::Internal) when the
    /// cost overflows.
    fn floor_cost(&self, value: Coins, levels: i32) -> Result<Coins, ApiError> {
        money(rules::floor_cost(
            value,
            levels,
            self.rates().floor_cost_mult,
        ))
    }

    /// Maximum extra floors.
    fn floor_cap(&self) -> u32 {
        self.rates().floor_cap
    }

    /// True when `style_id` is one of `economy.styles`.
    fn style_ok(&self, style_id: &str) -> bool {
        self.rates().styles.iter().any(|preset| preset == style_id)
    }

    /// Deposit APR as a fraction.
    ///
    /// # Errors
    ///
    /// [`ApiError::Internal`](crate::error::ApiError::Internal) when the
    /// live CEL expression fails. The default does not fail.
    fn deposit_apr(&self, _reality: &RealitySnapshot) -> Result<f64, ApiError> {
        Ok(self.rates().deposit_apr)
    }
}

fn money(result: Result<Coins, terra_core::domain::MoneyError>) -> Result<Coins, ApiError> {
    result.map_err(ApiError::internal)
}
