//! `economy.yaml`.
//!
//! Amounts are coins (`f64`). Use the `*_coins` methods for centi-coins.

use serde::{Deserialize, Serialize};

use crate::domain::{Coins, MoneyError, PlotKind};

/// Plot value, taxes, NPC market, and bankruptcy timings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EconomyConfig {
    /// Informational file version. Publish assigns the bundle version.
    pub version: u32,
    /// Coins granted to a new player.
    pub starter_grant: f64,
    /// Coins per square metre.
    ///
    /// Variables: [`PLOT_VALUE_PER_M2_VARS`](crate::cel::PLOT_VALUE_PER_M2_VARS).
    pub plot_value_per_m2_expr: String,
    /// Plot value in coins.
    ///
    /// Variables: [`PLOT_VALUE_VARS`](crate::cel::PLOT_VALUE_VARS).
    pub plot_value_expr: String,
    /// Multiplier applied inside `plot_value_expr` as `kind_mult`.
    pub kind_mult: KindMult,
    /// `rent_per_day = value * yield / 365`.
    pub rent_yield_per_year: f64,
    /// NPC buy and sell spreads.
    pub npc_market: NpcMarket,
    /// A P2P ask must sit within ± this fraction of value.
    pub p2p_band: f64,
    /// Fraction of a P2P price paid to the treasury.
    pub transfer_tax: f64,
    /// Tax rates before a council changes them.
    pub default_taxes: DefaultTaxes,
    /// Fraction of value spent on upkeep per year.
    pub upkeep_per_year_of_value: f64,
    /// Condition lost per local day when upkeep is unpaid is not this;
    /// this is the baseline daily decay.
    pub condition_decay_per_day: f64,
    /// Grace, fire sale, and fresh-start timings.
    pub bankruptcy: Bankruptcy,
    /// Shares of NPC plots by owner class. They must sum to 1.
    pub npc_owner_shares: NpcOwnerShares,
    /// Building style preset ids. The client maps ids to palettes.
    pub styles: Vec<String>,
    /// Costs of condition, style, and extra floors.
    pub upgrade: Upgrade,
    /// Auction increments and how long a fire sale stays open.
    pub auction: AuctionRules,
}

/// `kind_mult` keyed by [`PlotKind`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindMult {
    /// Residential multiplier.
    pub residential: f64,
    /// Commercial multiplier.
    pub commercial: f64,
    /// Mixed-use multiplier.
    pub mixed: f64,
    /// Civic multiplier. Zero means the formula yields no sale value.
    pub civic: f64,
    /// Industrial multiplier.
    pub industrial: f64,
    /// Fallback multiplier.
    pub other: f64,
}

impl KindMult {
    /// Multiplier for `kind`.
    #[must_use]
    pub const fn get(&self, kind: PlotKind) -> f64 {
        match kind {
            PlotKind::Residential => self.residential,
            PlotKind::Commercial => self.commercial,
            PlotKind::Mixed => self.mixed,
            PlotKind::Civic => self.civic,
            PlotKind::Industrial => self.industrial,
            PlotKind::Other => self.other,
        }
    }
}

/// NPC market spreads. Prices are fractions of the plot value, not coins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpcMarket {
    /// Fraction of value charged when a player buys from an NPC.
    pub sell_at: f64,
    /// Fraction of value paid when a player sells back, after the quick window.
    pub buy_back_at: f64,
    /// Days after purchase during which the lower buy-back applies.
    pub quick_resale_days: u32,
    /// Buy-back fraction inside [`Self::quick_resale_days`].
    pub quick_resale_buy_back_at: f64,
}

/// City tax defaults, as fractions per year or per sale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefaultTaxes {
    /// Property tax as a fraction of value per year.
    pub property_rate_per_year: f64,
    /// Sales tax as a fraction of revenue.
    pub sales_rate: f64,
}

/// Bankruptcy timings. `fire_sale_ratio` is a fraction of value, not coins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bankruptcy {
    /// Days of tax arrears before the plot goes bankrupt.
    pub grace_days: u32,
    /// Fire-sale price as a fraction of value.
    pub fire_sale_ratio: f64,
    /// Days after bankruptcy before demolition.
    pub reset_after_days: u32,
    /// Days before another fresh start is allowed.
    pub fresh_start_cooldown_days: u32,
}

/// How NPC plots are split between residents, companies, and the city.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpcOwnerShares {
    /// Resident share.
    pub resident: f64,
    /// Company share.
    pub company: f64,
    /// Municipality share.
    pub municipality: f64,
}

impl NpcOwnerShares {
    /// Sum of the three shares.
    #[must_use]
    pub fn total(&self) -> f64 {
        self.resident + self.company + self.municipality
    }
}

/// Upgrade prices, as fractions of value or dimensionless multipliers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upgrade {
    /// Condition repair cost as a fraction of value.
    pub condition_cost_ratio: f64,
    /// Extra cost of a floor relative to the base floor cost.
    pub floor_cost_mult: f64,
    /// Floors a player may add before a council or rule says otherwise.
    pub default_floor_cap: u32,
}

/// Auction rules. `min_increment_coins` is in coins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuctionRules {
    /// Minimum raise as a fraction of the current bid.
    pub min_increment_ratio: f64,
    /// Minimum raise in coins. The larger of the two applies.
    pub min_increment_coins: f64,
    /// Days a fire-sale auction stays open.
    pub fire_sale_days: u32,
}

impl EconomyConfig {
    /// Starter grant in centi-coins.
    ///
    /// # Errors
    ///
    /// [`MoneyError`] when the YAML amount is not finite.
    pub fn starter_grant_coins(&self) -> Result<Coins, MoneyError> {
        Coins::from_coins_f64(self.starter_grant)
    }

    /// Minimum auction increment in centi-coins.
    ///
    /// # Errors
    ///
    /// [`MoneyError`] when the YAML amount is not finite.
    pub fn min_increment(&self) -> Result<Coins, MoneyError> {
        Coins::from_coins_f64(self.auction.min_increment_coins)
    }
}
