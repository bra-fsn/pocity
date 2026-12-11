//! Pure money and geometry rules.
//!
//! Plot value, mortgage APR, and the seeded vacancy roll come from
//! `terra-core::economy` at the edge (`econ`). Everything below is the
//! arithmetic the handlers apply to those results: bands, ledger lines,
//! unit counts, and the quick-resale window.

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};

use terra_core::domain::{AccountId, CityId, Coins, LedgerAccount, MoneyError};

use super::model::BBox;

/// Bbox diagonal above this, in metres, returns rental clusters.
pub const CLUSTER_DIAGONAL_M: f64 = 3_000.0;

/// `ST_SnapToGrid` size in degrees for rental clusters.
pub const CLUSTER_GRID_DEG: f64 = 0.02;

/// Registry buildings loaded when computing NPC vacancies.
pub const NPC_BUILDING_CAP: usize = 5_000;

/// NPC vacancy pins returned on a close-in search.
pub const NPC_ITEM_CAP: usize = 200;

/// Buyable pins returned to onboarding.
pub const BUYABLE_LIMIT: usize = 50;

/// Mean Earth radius used for bbox and workplace distances.
const EARTH_M: f64 = 6_371_000.0;

/// Population stand-in is `area_km2 * 1000`, never above this.
const POPULATION_CAP: f64 = 2_000_000.0;

/// Numeric levers copied from the bundle. CEL results are not in here.
#[derive(Debug, Clone, PartialEq)]
pub struct Rates {
    /// NPC sell price as a fraction of value.
    pub sell_at: f64,
    /// NPC buy-back fraction after the quick window.
    pub buy_back_at: f64,
    /// Days after purchase during which the lower buy-back applies.
    pub quick_resale_days: u32,
    /// Buy-back fraction inside the quick window.
    pub quick_resale_at: f64,
    /// Ask must sit within ± this fraction of value.
    pub p2p_band: f64,
    /// Fraction of a P2P price paid to the treasury.
    pub transfer_tax: f64,
    /// `rent_per_day = value * yield / 365`.
    pub rent_yield_per_year: f64,
    /// Listed unit rent must sit within ± this fraction of the unit rent.
    pub rental_band: f64,
    /// Floor area of one rental unit, in square metres.
    pub unit_area_m2: f64,
    /// Condition upgrade cost as a fraction of value.
    pub condition_cost_ratio: f64,
    /// Floor upgrade cost multiplier.
    pub floor_cost_mult: f64,
    /// Maximum floors a player may add.
    pub floor_cap: u32,
    /// Style preset ids.
    pub styles: Vec<String>,
    /// Minimum raise as a fraction of the current bid.
    pub min_increment_ratio: f64,
    /// Minimum raise.
    pub min_increment: Coins,
    /// Maximum principal as a fraction of value.
    pub ltv: f64,
    /// Mortgage term in days.
    pub term_days: u32,
    /// Repair cost as a fraction of value times damage.
    pub repair_cost_ratio: f64,
    /// Mortgage APR used when the caller does not evaluate the CEL expression.
    pub mortgage_apr: f64,
    /// Deposit APR used when the caller does not evaluate the CEL expression.
    pub deposit_apr: f64,
}

impl Rates {
    /// Contract defaults from `economy.yaml`, `housing.yaml`, and `bank.yaml`.
    ///
    /// Tests use this so a missing config bundle still exercises the
    /// published numbers. The live path reads the bundle.
    #[must_use]
    #[cfg(test)]
    pub fn contract_defaults() -> Self {
        Self {
            sell_at: 1.0,
            buy_back_at: 0.85,
            quick_resale_days: 30,
            quick_resale_at: 0.75,
            p2p_band: 0.5,
            transfer_tax: 0.02,
            rent_yield_per_year: 0.055,
            rental_band: 0.5,
            unit_area_m2: 60.0,
            condition_cost_ratio: 0.3,
            floor_cost_mult: 1.2,
            floor_cap: 3,
            styles: vec![
                "classic".to_owned(),
                "pastel".to_owned(),
                "modern".to_owned(),
                "brick".to_owned(),
                "timber".to_owned(),
                "mediterranean".to_owned(),
            ],
            min_increment_ratio: 0.01,
            min_increment: Coins::from_centi(100),
            ltv: 0.7,
            term_days: 3_650,
            repair_cost_ratio: 0.6,
            mortgage_apr: 0.095,
            deposit_apr: 0.055,
        }
    }

    /// Copy the numeric levers out of a compiled config bundle.
    ///
    /// Mortgage and deposit APR stay at the contract stand-in. The live
    /// pricing path evaluates those CEL expressions itself.
    #[must_use]
    pub fn from_bundle(bundle: &terra_core::config::Bundle) -> Self {
        let economy = &bundle.economy;
        let min_increment = Coins::from_coins_f64(economy.auction.min_increment_coins)
            .unwrap_or(Coins::from_centi(100));
        Self {
            sell_at: economy.npc_market.sell_at,
            buy_back_at: economy.npc_market.buy_back_at,
            quick_resale_days: economy.npc_market.quick_resale_days,
            quick_resale_at: economy.npc_market.quick_resale_buy_back_at,
            p2p_band: economy.p2p_band,
            transfer_tax: economy.transfer_tax,
            rent_yield_per_year: economy.rent_yield_per_year,
            rental_band: bundle.housing.rental_band,
            unit_area_m2: bundle.housing.unit_area_m2,
            condition_cost_ratio: economy.upgrade.condition_cost_ratio,
            floor_cost_mult: economy.upgrade.floor_cost_mult,
            floor_cap: economy.upgrade.default_floor_cap,
            styles: economy.styles.clone(),
            min_increment_ratio: economy.auction.min_increment_ratio,
            min_increment,
            ltv: bundle.bank.mortgage.ltv,
            term_days: bundle.bank.mortgage.term_days,
            repair_cost_ratio: bundle.hazards.insurance.repair_cost_ratio,
            mortgage_apr: 0.095,
            deposit_apr: 0.055,
        }
    }
}

/// Population used for the city size factor. A missing count becomes
/// `area_km2 × 1000`, capped at 2,000,000.
#[must_use]
pub fn effective_population(population: Option<i32>, area_km2: f64) -> f64 {
    if let Some(pop) = population.filter(|value| *value > 0) {
        return f64::from(pop);
    }
    (area_km2 * 1_000.0).clamp(0.0, POPULATION_CAP)
}

/// NPC purchase price.
///
/// # Errors
///
/// [`MoneyError`] when the scaled price is not finite.
pub fn buy_price(value: Coins, sell_at: f64) -> Result<Coins, MoneyError> {
    value.checked_mul_f64(sell_at)
}

/// NPC buy-back. Inside `quick_resale_days` of `acquired_at` the lower
/// fraction applies, which is 75% with the published config.
///
/// # Errors
///
/// [`MoneyError`] when the scaled price is not finite.
pub fn sell_back_price(
    value: Coins,
    acquired_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    rates: &Rates,
) -> Result<Coins, MoneyError> {
    let ratio = sell_back_ratio(acquired_at, now, rates);
    value.checked_mul_f64(ratio)
}

/// Fraction of value the NPC pays.
#[must_use]
pub fn sell_back_ratio(
    acquired_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    rates: &Rates,
) -> f64 {
    match acquired_at {
        Some(acquired) if within_quick_resale(acquired, now, rates.quick_resale_days) => {
            rates.quick_resale_at
        }
        _ => rates.buy_back_at,
    }
}

/// True when `now` is within `days` of `acquired`, inclusive of the last day.
#[must_use]
pub fn within_quick_resale(acquired: DateTime<Utc>, now: DateTime<Utc>, days: u32) -> bool {
    let age = now.signed_duration_since(acquired);
    age <= TimeDelta::days(i64::from(days))
}

/// Whole-building rent per day.
///
/// # Errors
///
/// [`MoneyError`] when the yield is not finite.
pub fn building_rent(value: Coins, yield_per_year: f64) -> Result<Coins, MoneyError> {
    value.checked_mul_f64(yield_per_year / 365.0)
}

/// Inclusive ±`fraction` band around `value`.
///
/// # Errors
///
/// [`MoneyError`] when either edge is not finite.
pub fn band(value: Coins, fraction: f64) -> Result<(Coins, Coins), MoneyError> {
    let low = value.checked_mul_f64(1.0 - fraction)?;
    let high = value.checked_mul_f64(1.0 + fraction)?;
    Ok((low, high))
}

/// True when `amount` sits inside the inclusive band.
///
/// # Errors
///
/// [`MoneyError`] when the band cannot be computed.
pub fn in_band(amount: Coins, value: Coins, fraction: f64) -> Result<bool, MoneyError> {
    let (low, high) = band(value, fraction)?;
    Ok(amount >= low && amount <= high)
}

/// Transfer tax on a P2P price.
///
/// # Errors
///
/// [`MoneyError`] when the tax is not finite.
pub fn transfer_tax(price: Coins, rate: f64) -> Result<Coins, MoneyError> {
    price.checked_mul_f64(rate)
}

/// Units in a residential or mixed building.
///
/// `max(1, floor(area_m2 × max(1, levels) × 0.8 / unit_area_m2))`.
#[must_use]
pub fn units_in_building(area_m2: f64, levels: i32, unit_area_m2: f64) -> u32 {
    if unit_area_m2 <= 0.0 || !area_m2.is_finite() {
        return 1;
    }
    let levels = f64::from(levels.max(1));
    let raw = (area_m2 * levels * 0.8 / unit_area_m2).floor();
    u32_from_nonneg(raw).max(1)
}

/// One unit's rent: building rent × `unit_area / (area × max(1, levels))`.
///
/// # Errors
///
/// [`MoneyError`] when the scaled rent is not finite.
pub fn unit_rent(
    building_rent: Coins,
    area_m2: f64,
    levels: i32,
    unit_area_m2: f64,
) -> Result<Coins, MoneyError> {
    let denom = area_m2 * f64::from(levels.max(1));
    if denom <= 0.0 || !unit_area_m2.is_finite() {
        return Ok(Coins::ZERO);
    }
    building_rent.checked_mul_f64(unit_area_m2 / denom)
}

/// NPC units offered today.
///
/// `round(units × vacancy_rate)`, and at least 1 when the daily roll
/// falls inside the vacancy rate. The live path asks
/// `economy::npc::npc_vacant_units`, which mixes the plot seed with the
/// local date. This helper is the same rule with an FNV stand-in so the
/// service tests do not depend on that module.
#[must_use]
pub fn npc_vacant_units(plot_id: &str, units: u32, vacancy_rate: f64, date: NaiveDate) -> u32 {
    let rate = vacancy_rate.clamp(0.0, 1.0);
    let expected = f64::from(units) * rate;
    let mut count = u32_from_nonneg(expected.round());
    if count == 0 && seeded_vacant(plot_id, date, rate) {
        count = 1;
    }
    count.min(units.max(1))
}

/// Condition upgrade cost: `value × (1 − condition) × ratio`.
///
/// # Errors
///
/// [`MoneyError`] when the cost is not finite.
pub fn condition_cost(value: Coins, condition: f64, ratio: f64) -> Result<Coins, MoneyError> {
    let missing = (1.0 - condition.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    value.checked_mul_f64(missing * ratio)
}

/// Floor upgrade cost: `value / max(1, levels) × multiplier`.
///
/// # Errors
///
/// [`MoneyError`] when the cost is not finite.
pub fn floor_cost(value: Coins, levels: i32, multiplier: f64) -> Result<Coins, MoneyError> {
    let levels = i64::from(levels.max(1));
    let per_floor = Coins::from_centi(value.centi().checked_div(levels).unwrap_or(0));
    per_floor.checked_mul_f64(multiplier)
}

/// Uninsured repair cost: `value × damage × ratio`.
///
/// # Errors
///
/// [`MoneyError`] when the cost is not finite.
pub fn repair_cost(value: Coins, damage: f64, ratio: f64) -> Result<Coins, MoneyError> {
    let damage = damage.clamp(0.0, 1.0);
    value.checked_mul_f64(damage * ratio)
}

/// Smallest acceptable next bid.
///
/// With no current bid the floor is `min_bid`. Otherwise the bid must
/// clear the current top by `max(top × ratio, min_increment)` and still
/// meet `min_bid`.
///
/// # Errors
///
/// [`MoneyError`] when the increment overflows.
pub fn minimum_bid(
    top: Option<Coins>,
    min_bid: Coins,
    ratio: f64,
    min_increment: Coins,
) -> Result<Coins, MoneyError> {
    let Some(top) = top else {
        return Ok(min_bid);
    };
    let from_ratio = top.checked_mul_f64(ratio)?;
    let increment = if from_ratio > min_increment {
        from_ratio
    } else {
        min_increment
    };
    let raised = top.checked_add(increment)?;
    if raised > min_bid {
        Ok(raised)
    } else {
        Ok(min_bid)
    }
}

/// Principal offered against `value`.
///
/// # Errors
///
/// [`MoneyError`] when the principal is not finite.
pub fn mortgage_principal(value: Coins, ltv: f64) -> Result<Coins, MoneyError> {
    value.checked_mul_f64(ltv)
}

/// Daily annuity that amortises `principal` over `term_days` at `apr`.
///
/// A zero rate spreads the principal evenly. Otherwise
/// `P × r / (1 − (1 + r)^(−n))` with `r = apr / 365`.
///
/// # Errors
///
/// [`MoneyError`] when the payment is not finite.
pub fn annuity_per_day(principal: Coins, apr: f64, term_days: u32) -> Result<Coins, MoneyError> {
    if term_days == 0 || principal.centi() <= 0 {
        return Ok(Coins::ZERO);
    }
    let days = f64::from(term_days);
    if apr <= 0.0 {
        return principal.checked_mul_f64(1.0 / days);
    }
    let daily = apr / 365.0;
    let growth = (1.0 + daily).powf(-days);
    let denom = 1.0 - growth;
    if denom <= 0.0 || !denom.is_finite() {
        return principal.checked_mul_f64(1.0 / days);
    }
    principal.checked_mul_f64(daily / denom)
}

/// Cash purchase: the player pays `system:burn`.
///
/// # Errors
///
/// [`MoneyError`] when negating the price overflows.
pub fn npc_buy_lines(
    buyer: AccountId,
    price: Coins,
) -> Result<Vec<(LedgerAccount, Coins)>, MoneyError> {
    Ok(vec![
        (LedgerAccount::Player(buyer), neg(price)?),
        (LedgerAccount::Burn, price),
    ])
}

/// Mortgaged NPC purchase, one balanced transaction.
///
/// The player pays `price − principal`. The principal is minted and
/// burned in the same transaction, so it never sits in the wallet.
///
/// # Errors
///
/// [`MoneyError`] when a line overflows.
pub fn mortgage_buy_lines(
    buyer: AccountId,
    price: Coins,
    principal: Coins,
) -> Result<Vec<(LedgerAccount, Coins)>, MoneyError> {
    let principal = if principal > price { price } else { principal };
    let down = price.checked_sub(principal)?;
    Ok(vec![
        (LedgerAccount::Player(buyer), neg(down)?),
        (LedgerAccount::Mint, neg(principal)?),
        (LedgerAccount::Burn, price),
    ])
}

/// NPC buy-back. The player receives `gross − repay`; the repayment is burned.
///
/// # Errors
///
/// [`MoneyError`] when a line overflows.
pub fn sell_back_lines(
    seller: AccountId,
    gross: Coins,
    repay: Coins,
) -> Result<Vec<(LedgerAccount, Coins)>, MoneyError> {
    let repay = if repay > gross { gross } else { repay };
    let net = gross.checked_sub(repay)?;
    let mut lines = vec![
        (LedgerAccount::Mint, neg(gross)?),
        (LedgerAccount::Player(seller), net),
    ];
    if repay.centi() > 0 {
        lines.push((LedgerAccount::Burn, repay));
    }
    Ok(lines)
}

/// P2P sale. Three lines when nothing is repaid; a fourth burn when a
/// mortgage is paid out of the seller's proceeds.
///
/// # Errors
///
/// [`MoneyError`] when a line overflows.
pub fn p2p_lines(
    buyer: AccountId,
    seller: AccountId,
    city: CityId,
    ask: Coins,
    tax: Coins,
    repay: Coins,
) -> Result<Vec<(LedgerAccount, Coins)>, MoneyError> {
    let repay = if repay > ask { ask } else { repay };
    let seller_net = ask.checked_sub(repay)?;
    let total = ask.checked_add(tax)?;
    let mut lines = vec![
        (LedgerAccount::Player(buyer), neg(total)?),
        (LedgerAccount::Player(seller), seller_net),
        (LedgerAccount::Treasury(city), tax),
    ];
    if repay.centi() > 0 {
        lines.push((LedgerAccount::Burn, repay));
    }
    Ok(lines)
}

/// Escrow a bid, refunding the same bidder's previous escrow in the same
/// transaction so the wallet only moves by the difference.
///
/// # Errors
///
/// [`MoneyError`] when a line overflows.
pub fn bid_lines(
    bidder: AccountId,
    amount: Coins,
    previous: Coins,
) -> Result<Vec<(LedgerAccount, Coins)>, MoneyError> {
    // Refund first so a ledger that checks each line still stays non-negative.
    let mut lines = Vec::with_capacity(4);
    if previous.centi() > 0 {
        lines.push((LedgerAccount::Escrow(bidder), neg(previous)?));
        lines.push((LedgerAccount::Player(bidder), previous));
    }
    lines.push((LedgerAccount::Player(bidder), neg(amount)?));
    lines.push((LedgerAccount::Escrow(bidder), amount));
    Ok(lines)
}

/// First day's rent. An NPC landlord is `system:burn`.
///
/// # Errors
///
/// [`MoneyError`] when negating the rent overflows.
pub fn rent_lines(
    tenant: AccountId,
    landlord: Option<AccountId>,
    rent: Coins,
) -> Result<Vec<(LedgerAccount, Coins)>, MoneyError> {
    let credit = match landlord {
        Some(account) => LedgerAccount::Player(account),
        None => LedgerAccount::Burn,
    };
    Ok(vec![
        (LedgerAccount::Player(tenant), neg(rent)?),
        (credit, rent),
    ])
}

/// Burn `cost` from the player's wallet (upgrade or repair).
///
/// # Errors
///
/// [`MoneyError`] when negating the cost overflows.
pub fn burn_lines(
    payer: AccountId,
    cost: Coins,
) -> Result<Vec<(LedgerAccount, Coins)>, MoneyError> {
    Ok(vec![
        (LedgerAccount::Player(payer), neg(cost)?),
        (LedgerAccount::Burn, cost),
    ])
}

/// Move coins between the wallet and `deposit:`.
///
/// # Errors
///
/// [`MoneyError`] when negating the amount overflows.
pub fn deposit_lines(
    account: AccountId,
    amount: Coins,
    withdraw: bool,
) -> Result<Vec<(LedgerAccount, Coins)>, MoneyError> {
    let (from, to) = if withdraw {
        (
            LedgerAccount::Deposit(account),
            LedgerAccount::Player(account),
        )
    } else {
        (
            LedgerAccount::Player(account),
            LedgerAccount::Deposit(account),
        )
    };
    Ok(vec![(from, neg(amount)?), (to, amount)])
}

/// True when the signed centi-coin lines sum to zero.
#[must_use]
pub fn lines_balance(lines: &[(LedgerAccount, Coins)]) -> bool {
    let mut sum = 0i64;
    for (_, amount) in lines {
        match sum.checked_add(amount.centi()) {
            Some(next) => sum = next,
            None => return false,
        }
    }
    sum == 0
}

/// How much `account` must already hold for these lines.
///
/// A net credit requires nothing. A net debit requires that many centi-coins.
pub fn required_balance(lines: &[(LedgerAccount, Coins)], account: LedgerAccount) -> Coins {
    let mut net = 0i64;
    for (line_account, amount) in lines {
        if *line_account == account {
            net = net.saturating_add(amount.centi());
        }
    }
    if net < 0 {
        Coins::from_centi(-net)
    } else {
        Coins::ZERO
    }
}

/// Great-circle distance in metres.
#[must_use]
pub fn haversine_m(lon1: f64, lat1: f64, lon2: f64, lat2: f64) -> f64 {
    let to_rad = std::f64::consts::PI / 180.0;
    let dlat = (lat2 - lat1) * to_rad;
    let dlon = (lon2 - lon1) * to_rad;
    let lat1 = lat1 * to_rad;
    let lat2 = lat2 * to_rad;
    let a = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
    let c = 2.0 * a.sqrt().asin();
    EARTH_M * c
}

/// Diagonal of a bbox in metres.
#[must_use]
pub fn bbox_diagonal_m(bbox: BBox) -> f64 {
    haversine_m(bbox.west, bbox.south, bbox.east, bbox.north)
}

/// Parse `w,s,e,n`.
#[must_use]
pub fn parse_bbox(text: &str) -> Option<BBox> {
    let mut parts = text.split(',');
    let west: f64 = parts.next()?.trim().parse().ok()?;
    let south: f64 = parts.next()?.trim().parse().ok()?;
    let east: f64 = parts.next()?.trim().parse().ok()?;
    let north: f64 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    if !west.is_finite() || !south.is_finite() || !east.is_finite() || !north.is_finite() {
        return None;
    }
    if west > east || south > north {
        return None;
    }
    Some(BBox {
        west,
        south,
        east,
        north,
    })
}

/// Cell origin for `ST_SnapToGrid` with origin 0.
#[must_use]
pub fn snap_grid(coord: f64, grid: f64) -> f64 {
    if grid <= 0.0 || !coord.is_finite() {
        return coord;
    }
    (coord / grid).floor() * grid
}

/// Local calendar date in an IANA zone. An unknown zone falls back to UTC.
#[must_use]
pub fn local_date(now: DateTime<Utc>, tz_name: &str) -> NaiveDate {
    match tz_name.parse::<chrono_tz::Tz>() {
        Ok(tz) => now.with_timezone(&tz).date_naive(),
        Err(_) => now.date_naive(),
    }
}

/// Negate a non-negative amount.
///
/// # Errors
///
/// [`MoneyError::Overflow`](MoneyError::Overflow) when the negation does not fit.
pub fn neg(amount: Coins) -> Result<Coins, MoneyError> {
    Coins::ZERO.checked_sub(amount)
}

fn seeded_vacant(plot_id: &str, date: NaiveDate, rate: f64) -> bool {
    if rate <= 0.0 {
        return false;
    }
    if rate >= 1.0 {
        return true;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in format!("plot:{plot_id}:{date}").bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    // The top 53 bits are an exact `f64` fraction in `[0, 1)`.
    #[allow(clippy::cast_precision_loss)]
    let roll = {
        let numer = (hash >> 11) as f64;
        let denom = (1_u64 << 53) as f64;
        numer / denom
    };
    roll < rate
}

fn u32_from_nonneg(value: f64) -> u32 {
    if !value.is_finite() || value <= 0.0 {
        return 0;
    }
    if value >= f64::from(u32::MAX) {
        return u32::MAX;
    }
    // `value` is finite, non-negative, and below 2^32. There is no
    // checked conversion from `f64` to `u32` in the standard library.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        value as u32
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn rates() -> Rates {
        Rates::contract_defaults()
    }

    fn coins(centi: i64) -> Coins {
        Coins::from_centi(centi)
    }

    fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
        match result {
            Ok(value) => value,
            Err(err) => panic!("unexpected error: {err:?}"),
        }
    }

    fn noon() -> DateTime<Utc> {
        match Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0) {
            chrono::LocalResult::Single(stamp) => stamp,
            _ => panic!("timestamp"),
        }
    }

    #[test]
    fn immediate_sell_back_is_seventy_five_percent() {
        let now = noon();
        let value = coins(1_000_000);
        let price = must(sell_back_price(value, Some(now), now, &rates()));
        assert_eq!(price.centi(), 750_000);
        assert_eq!(sell_back_ratio(Some(now), now, &rates()), 0.75);
        let later = now + TimeDelta::days(31);
        let full = must(sell_back_price(value, Some(now), later, &rates()));
        assert_eq!(full.centi(), 850_000);
    }

    #[test]
    fn buy_then_sell_lines_return_seventy_five_percent() {
        let account = AccountId::from_uuid(uuid::Uuid::nil());
        let buy = must(buy_price(coins(1_000_000), rates().sell_at));
        let sell = coins(750_000);
        let bought = must(npc_buy_lines(account, buy));
        let sold = must(sell_back_lines(account, sell, Coins::ZERO));
        assert!(lines_balance(&bought));
        assert!(lines_balance(&sold));
        assert_eq!(
            required_balance(&bought, LedgerAccount::Player(account)).centi(),
            1_000_000
        );
        assert_eq!(
            sold.iter()
                .find(|(acct, _)| *acct == LedgerAccount::Player(account))
                .map(|(_, amount)| amount.centi()),
            Some(750_000)
        );
    }

    #[test]
    fn mortgage_lines_mint_and_burn_the_principal() {
        let account = AccountId::from_uuid(uuid::Uuid::from_u128(1));
        let lines = must(mortgage_buy_lines(
            account,
            coins(1_000_000),
            coins(700_000),
        ));
        assert!(lines_balance(&lines));
        assert_eq!(
            required_balance(&lines, LedgerAccount::Player(account)).centi(),
            300_000
        );
        assert_eq!(
            lines
                .iter()
                .find(|(acct, _)| *acct == LedgerAccount::Mint)
                .map(|(_, amount)| amount.centi()),
            Some(-700_000)
        );
        assert_eq!(
            lines
                .iter()
                .find(|(acct, _)| *acct == LedgerAccount::Burn)
                .map(|(_, amount)| amount.centi()),
            Some(1_000_000)
        );
    }

    #[test]
    fn p2p_without_a_mortgage_has_three_lines() {
        let buyer = AccountId::from_uuid(uuid::Uuid::from_u128(1));
        let seller = AccountId::from_uuid(uuid::Uuid::from_u128(2));
        let tax = must(transfer_tax(coins(1_000_000), 0.02));
        assert_eq!(tax.centi(), 20_000);
        let lines = must(p2p_lines(
            buyer,
            seller,
            CityId::new(1),
            coins(1_000_000),
            tax,
            Coins::ZERO,
        ));
        assert_eq!(lines.len(), 3);
        assert!(lines_balance(&lines));
        assert_eq!(
            required_balance(&lines, LedgerAccount::Player(buyer)).centi(),
            1_020_000
        );
    }

    #[test]
    fn bid_refund_nets_to_the_increment() {
        let bidder = AccountId::from_uuid(uuid::Uuid::from_u128(3));
        let lines = must(bid_lines(bidder, coins(1_300), coins(1_000)));
        assert!(lines_balance(&lines));
        assert_eq!(
            required_balance(&lines, LedgerAccount::Player(bidder)).centi(),
            300
        );
        assert_eq!(
            required_balance(&lines, LedgerAccount::Escrow(bidder)),
            Coins::ZERO
        );
        let floor = must(minimum_bid(Some(coins(10_000)), coins(1), 0.01, coins(100)));
        assert_eq!(floor.centi(), 10_100);
        let tiny = must(minimum_bid(Some(coins(10)), coins(1), 0.01, coins(100)));
        assert_eq!(tiny.centi(), 110);
    }

    #[test]
    fn unit_count_and_rent_follow_the_contract() {
        // 1000 m² × 2 levels × 0.8 / 60 = 26.666 → 26 units.
        assert_eq!(units_in_building(1_000.0, 2, 60.0), 26);
        assert_eq!(units_in_building(10.0, 1, 60.0), 1);
        let rent = must(unit_rent(coins(100_000), 1_000.0, 2, 60.0));
        // 100_000 × 60 / 2000 = 3_000.
        assert_eq!(rent.centi(), 3_000);
    }

    #[test]
    fn vacancy_is_stable_for_a_date() {
        let Some(day) = NaiveDate::from_ymd_opt(2026, 6, 1) else {
            panic!("date")
        };
        let first = npc_vacant_units("w1", 10, 0.05, day);
        let second = npc_vacant_units("w1", 10, 0.05, day);
        assert_eq!(first, second);
        assert!(first <= 10);
    }

    #[test]
    fn population_fallback_caps_at_two_million() {
        assert_eq!(effective_population(Some(50), 10.0), 50.0);
        assert_eq!(effective_population(None, 10.0), 10_000.0);
        assert_eq!(effective_population(None, 5_000.0), POPULATION_CAP);
        assert_eq!(effective_population(Some(0), 3.0), 3_000.0);
    }

    #[test]
    fn bbox_over_three_kilometres_uses_clusters() {
        let small = BBox {
            west: 19.04,
            south: 47.49,
            east: 19.05,
            north: 47.50,
        };
        let wide = BBox {
            west: 19.0,
            south: 47.4,
            east: 19.2,
            north: 47.6,
        };
        assert!(bbox_diagonal_m(small) < CLUSTER_DIAGONAL_M);
        assert!(bbox_diagonal_m(wide) > CLUSTER_DIAGONAL_M);
        let Some(parsed) = parse_bbox("19.0,47.4,19.2,47.6") else {
            panic!("bbox")
        };
        assert_eq!(parsed, wide);
        assert!(parse_bbox("19,47").is_none());
    }

    #[test]
    fn annuity_exceeds_a_straight_principal_split() {
        let payment = must(annuity_per_day(coins(700_000), 0.095, 3_650));
        let straight = 700_000 / 3_650;
        assert!(payment.centi() > straight);
        assert!(payment.centi() < straight * 3);
    }
}
