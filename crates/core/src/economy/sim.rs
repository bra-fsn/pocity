//! Offline city simulation used by `configctl simulate`.
//!
//! The run is deterministic. It does not call the clock. The only I/O is
//! reading `config/sim/<city>.yaml`, which `configctl` does not pass in.
//!
//! Wages assume a full-needs shift. Breakfast charges the home-food basket
//! plus one café ticket, then [`needs::restore`] puts back a full awake day
//! of decay so the needs clamp to 100. Each work hour decays one hour and
//! restores that same full day before [`needs::productivity`], so the wage
//! is the full-needs wage from `BALANCE.md`. Homeless avatars then take
//! `housing.homeless.productivity_mult`. Unit rent follows the rental-unit
//! rule, which is larger than the whole-building rent of a 40 m² flat.
//!
//! Filler surplus (wage minted minus living costs burned) is burned at the
//! end of the day as an NPC purchase, so a workday's personal cashflow does
//! not move the coin supply. Probe avatars are not sunk. Business revenue is
//! minted and stock, staff, and upkeep are burned even when the owner's
//! wallet is empty. Sales tax and property tax move coins to the treasury
//! and do not change the supply.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use chrono::{NaiveDate, TimeDelta};
use serde::Deserialize;
use thiserror::Error;
use uuid::Uuid;

use crate::cel::CompiledBundle;
use crate::config::{Categories, NeedPoints};
use crate::domain::{
    AccountId, ActivityKind, BusinessCategory, Coins, Housing, LedgerKind, Needs, OpeningHours,
    PlotId, PlotKind, PriceLevel, Seniority, Traits,
};
use crate::reality::RealitySnapshot;

use super::business::{self};
use super::demand::{self, Competitor};
use super::error::EconomyError;
use super::indices::{self, Indices};
use super::inputs::{AvatarFacts, BusinessFacts, CityFacts, HourFacts, PlotFacts, WeatherSample};
use super::needs;
use super::routine;
use super::tax;
use super::util;
use super::value;
use super::wages;

/// Inputs for one offline run. `configctl simulate` builds this from
/// `--city` and `--days`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimScenario {
    city: String,
    days: u32,
}

impl SimScenario {
    /// A run for `city` lasting `days` game days.
    #[must_use]
    pub fn new(city: impl Into<String>, days: u32) -> Self {
        Self {
            city: city.into(),
            days,
        }
    }

    /// City id or scenario name, for example `budapest`.
    #[must_use]
    pub fn city(&self) -> &str {
        &self.city
    }

    /// Number of game days requested.
    #[must_use]
    pub const fn days(&self) -> u32 {
        self.days
    }
}

/// One simulated day.
#[derive(Debug, Clone, PartialEq)]
pub struct SimDay {
    /// Day number, starting at 1.
    pub index: u32,
    /// Coin supply at the end of the day.
    pub supply: Coins,
    /// Coins minted during the day.
    pub minted: Coins,
    /// Coins burned during the day.
    pub burned: Coins,
    /// Lower median wallet at the end of the day.
    pub median_balance: Coins,
    /// Lowest business profit for the day.
    pub business_profit_min: Coins,
    /// Lower-median business profit for the day.
    pub business_profit_p50: Coins,
    /// Highest business profit for the day.
    pub business_profit_max: Coins,
    /// NPC customers divided by demand, per category.
    pub npc_share: BTreeMap<String, f64>,
    /// Smallest NPC share across categories.
    pub npc_share_min: f64,
    /// Avatars with no home.
    pub homeless: u32,
    /// Avatars who pay rent.
    pub renters: u32,
    /// Avatars who own their home.
    pub owners: u32,
    /// Minted centi-coins by ledger kind.
    pub minted_by_kind: BTreeMap<String, i64>,
    /// Burned centi-coins by ledger kind.
    pub burned_by_kind: BTreeMap<String, i64>,
}

/// A named avatar whose surplus is not sunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeReport {
    /// Scenario id.
    pub id: String,
    /// Profession id.
    pub profession: String,
    /// Where the probe sleeps.
    pub housing: Housing,
    /// Balance after the starter grant.
    pub start_balance: Coins,
    /// Balance after the last day.
    pub end_balance: Coins,
}

impl ProbeReport {
    /// End balance minus start balance, in centi-coins.
    #[must_use]
    pub fn net_centi(&self) -> i64 {
        self.end_balance
            .centi()
            .saturating_sub(self.start_balance.centi())
    }
}

/// Per-day totals for one scenario.
#[derive(Debug, Clone, PartialEq)]
pub struct SimReport {
    rows: Vec<SimDay>,
    probes: Vec<ProbeReport>,
    opening_supply: Coins,
}

impl SimReport {
    /// Days covered by the report.
    #[must_use]
    pub fn days(&self) -> u32 {
        u32::try_from(self.rows.len()).unwrap_or(u32::MAX)
    }

    /// One row per simulated day.
    #[must_use]
    pub fn daily(&self) -> &[SimDay] {
        &self.rows
    }

    /// Named avatars, in scenario order.
    #[must_use]
    pub fn probes(&self) -> &[ProbeReport] {
        &self.probes
    }

    /// Supply after starter grants and before day 1.
    pub const fn opening_supply(&self) -> Coins {
        self.opening_supply
    }
}

impl fmt::Display for SimReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            formatter,
            "simulation report ({} days), opening supply {}",
            self.days(),
            fmt_coins(self.opening_supply.centi())
        )?;
        writeln!(
            formatter,
            "day supply minted burned median profit_p50 npc_min homeless renters owners"
        )?;
        for day in &self.rows {
            writeln!(
                formatter,
                "{:>3} {} {} {} {} {} {:.4} {} {} {}",
                day.index,
                fmt_coins(day.supply.centi()),
                fmt_coins(day.minted.centi()),
                fmt_coins(day.burned.centi()),
                fmt_coins(day.median_balance.centi()),
                fmt_coins(day.business_profit_p50.centi()),
                day.npc_share_min,
                day.homeless,
                day.renters,
                day.owners
            )?;
            writeln!(formatter, "    minted: {}", fmt_kinds(&day.minted_by_kind))?;
            writeln!(formatter, "    burned: {}", fmt_kinds(&day.burned_by_kind))?;
            writeln!(
                formatter,
                "    profit: min {} p50 {} max {}",
                fmt_coins(day.business_profit_min.centi()),
                fmt_coins(day.business_profit_p50.centi()),
                fmt_coins(day.business_profit_max.centi())
            )?;
            writeln!(formatter, "    npc_share: {}", fmt_shares(&day.npc_share))?;
        }
        writeln!(formatter, "probes:")?;
        for probe in &self.probes {
            writeln!(
                formatter,
                "  {} {} {} start {} end {} net {}",
                probe.id,
                probe.profession,
                probe.housing.as_str(),
                fmt_coins(probe.start_balance.centi()),
                fmt_coins(probe.end_balance.centi()),
                fmt_coins(probe.net_centi())
            )?;
        }
        Ok(())
    }
}

/// Why [`run`] did not produce a report.
#[derive(Debug, Error)]
pub enum EconomyStubError {
    /// Kept so `configctl` still compiles. [`run`] does not return this.
    #[error("economy simulation is not available")]
    NotAvailable,
    /// A finished run broke `features.sim_bounds`.
    #[error("simulation bounds exceeded: {0}")]
    Bounds(String),
    /// The scenario file is missing or not usable.
    #[error("simulation scenario: {0}")]
    Scenario(String),
    /// A rule failed while the days were running.
    #[error("simulation failed: {0}")]
    Failed(String),
}

/// Runs the offline city simulation.
///
/// # Errors
///
/// [`EconomyStubError::Scenario`] when `config/sim/<city>.yaml` cannot be
/// loaded, [`EconomyStubError::Failed`] when a rule rejects an input, and
/// [`EconomyStubError::Bounds`] when a day breaks `features.sim_bounds`.
/// [`EconomyStubError::NotAvailable`] is not returned.
pub fn run(
    bundle: &CompiledBundle,
    reality: &RealitySnapshot,
    scenario: &SimScenario,
) -> Result<SimReport, EconomyStubError> {
    let file = load_scenario(scenario)?;
    let mut prepared = prepare(bundle, reality, &file)?;
    let mut rows = Vec::with_capacity(usize::try_from(scenario.days()).unwrap_or(0));
    let mut prev_supply = prepared.books.supply;
    let mut prev_share: BTreeMap<String, f64> = BTreeMap::new();
    let bounds = bundle.bundle().features.sim_bounds.clone();
    for day in 0..scenario.days() {
        let row = simulate_day(bundle, reality, &file, &mut prepared, day)?;
        check_supply(
            row.index,
            prev_supply,
            row.supply.centi(),
            bounds.max_supply_drift_per_day,
        )?;
        check_shares(
            row.index,
            &prev_share,
            &row.npc_share,
            bounds.max_npc_share_drop_per_day,
        )?;
        prev_supply = row.supply.centi();
        prev_share.clone_from(&row.npc_share);
        rows.push(row);
    }
    let report = SimReport {
        rows,
        probes: finish_probes(&prepared.people),
        opening_supply: prepared.opening_supply,
    };
    tracing::info!(
        city = scenario.city(),
        days = report.days(),
        "economy simulation finished"
    );
    Ok(report)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioFile {
    version: u32,
    country: String,
    population: Option<f64>,
    area_km2: f64,
    utc_offset_secs: i32,
    vacancy_rate: f64,
    price_index: f64,
    wage_index: f64,
    rent_area_m2: f64,
    filler_count: u32,
    filler_professions: Vec<String>,
    filler_housing: Vec<Housing>,
    sink_filler_surplus: bool,
    businesses: Vec<ScenarioShop>,
    probes: Vec<ScenarioProbe>,
    weather: ScenarioWeather,
    start_date: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioShop {
    category: String,
    area_m2: f64,
    staff: f64,
    price: PriceLevel,
    hours: OpeningHours,
    condition: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioProbe {
    id: String,
    profession: String,
    housing: Housing,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioWeather {
    cloud: f64,
    precip_mm_h: f64,
    precip_type: u8,
    temp_c: f64,
    wind_ms: f64,
    thunder: f64,
    vis_m: f64,
}

struct Person {
    probe_id: Option<String>,
    account_id: AccountId,
    profession: String,
    housing: Housing,
    hours_worked: u32,
    balance: Coins,
    start_balance: Coins,
    needs: Needs,
    wage_today: i64,
    living_today: i64,
    ate_today: bool,
}

struct Shop {
    owner: usize,
    category: String,
    category_kind: BusinessCategory,
    area_m2: f64,
    staff: f64,
    hours: OpeningHours,
    condition: f64,
    capacity: f64,
    attractiveness: f64,
    npc_attractiveness: f64,
    price_mult: f64,
    ticket: Coins,
    stock_ratio: f64,
    value: Coins,
    upkeep_hour: Coins,
    property_tax_day: Coins,
    profit_today: i64,
}

struct Prepared {
    people: Vec<Person>,
    shops: Vec<Shop>,
    books: Books,
    opening_supply: Coins,
    indices: Indices,
    city: CityFacts,
    home: PlotFacts,
    demand: BTreeMap<(String, u8), f64>,
    day_cover: NeedPoints,
}

fn load_scenario(scenario: &SimScenario) -> Result<ScenarioFile, EconomyStubError> {
    let file_name = scenario_file_name(scenario.city())?;
    let path = find_scenario(&file_name)?;
    let text = std::fs::read_to_string(&path)
        .map_err(|_| EconomyStubError::Scenario(format!("cannot read config/sim/{file_name}")))?;
    let file: ScenarioFile = serde_yaml::from_str(&text)
        .map_err(|_| EconomyStubError::Scenario(format!("cannot parse config/sim/{file_name}")))?;
    if file.version != 1 {
        return Err(EconomyStubError::Scenario(String::from(
            "unsupported scenario version",
        )));
    }
    validate_scenario(&file)?;
    Ok(file)
}

fn scenario_file_name(city: &str) -> Result<String, EconomyStubError> {
    let city = city.trim().to_ascii_lowercase();
    let first_ok = city
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_alphanumeric());
    let rest_ok = city
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
    if city.is_empty() || city.len() > 32 || !first_ok || !rest_ok {
        return Err(EconomyStubError::Scenario(format!(
            "invalid city name {city}"
        )));
    }
    Ok(format!("{city}.yaml"))
}

fn find_scenario(file_name: &str) -> Result<PathBuf, EconomyStubError> {
    let mut candidates = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        let mut dir = cwd;
        for _ in 0..8 {
            candidates.push(dir.join("config").join("sim").join(file_name));
            if !dir.pop() {
                break;
            }
        }
    }
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../config/sim")
            .join(file_name),
    );
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| EconomyStubError::Scenario(format!("missing config/sim/{file_name}")))
}

fn validate_scenario(file: &ScenarioFile) -> Result<(), EconomyStubError> {
    if file.country.trim().is_empty() {
        return Err(scenario_msg("country is empty"));
    }
    if !file.area_km2.is_finite() || file.area_km2 < 0.0 {
        return Err(scenario_msg("area_km2 must be finite and non-negative"));
    }
    if let Some(population) = file.population
        && (!population.is_finite() || population < 0.0)
    {
        return Err(scenario_msg("population must be finite and non-negative"));
    }
    if !(0.0..=1.0).contains(&file.vacancy_rate) {
        return Err(scenario_msg("vacancy_rate must be in 0..=1"));
    }
    if !file.price_index.is_finite() || file.price_index <= 0.0 {
        return Err(scenario_msg("price_index must be positive"));
    }
    if !file.wage_index.is_finite() || file.wage_index <= 0.0 {
        return Err(scenario_msg("wage_index must be positive"));
    }
    if !file.rent_area_m2.is_finite() || file.rent_area_m2 <= 0.0 {
        return Err(scenario_msg("rent_area_m2 must be positive"));
    }
    if file.filler_count > 0
        && (file.filler_professions.is_empty() || file.filler_housing.is_empty())
    {
        return Err(scenario_msg("filler lists must not be empty"));
    }
    if file.businesses.iter().any(ScenarioShop::owner_invalid) {
        return Err(scenario_msg(
            "business area, staff, or condition is invalid",
        ));
    }
    if file.probes.iter().any(|probe| probe.id.trim().is_empty()) {
        return Err(scenario_msg("probe id is empty"));
    }
    NaiveDate::parse_from_str(&file.start_date, "%Y-%m-%d")
        .map_err(|_| scenario_msg("start_date must be YYYY-MM-DD"))?;
    Ok(())
}

fn scenario_msg(text: impl Into<String>) -> EconomyStubError {
    EconomyStubError::Scenario(text.into())
}

#[allow(clippy::needless_pass_by_value)] // used as `map_err(failed)`
fn failed(err: EconomyError) -> EconomyStubError {
    EconomyStubError::Failed(err.to_string())
}

fn failed_msg(text: &str) -> EconomyStubError {
    EconomyStubError::Failed(String::from(text))
}

impl ScenarioShop {
    fn owner_invalid(&self) -> bool {
        !self.area_m2.is_finite()
            || self.area_m2 <= 0.0
            || !self.staff.is_finite()
            || self.staff < 0.0
            || !self.condition.is_finite()
    }
}

fn prepare(
    bundle: &CompiledBundle,
    reality: &RealitySnapshot,
    file: &ScenarioFile,
) -> Result<Prepared, EconomyStubError> {
    check_ids(bundle, file)?;
    let mut people = build_people(file)?;
    let mut shops = build_shops(bundle, file, &people)?;
    let weather = file.weather.to_sample();
    let home = home_plot(file.rent_area_m2)?;
    let mut indices = Indices::start(reality.cpi_rate, reality.wage_growth_rate);
    indices.price_index = file.price_index;
    indices.wage_index = file.wage_index;
    let city = city_facts(bundle, file, people.len(), indices);
    refresh_shop_values(bundle, reality, &city, &mut shops)?;
    let demand = cache_demand(bundle, reality, file, &city, &weather, &shops)?;
    let mut books = Books::default();
    let grant = starter_grant(bundle)?;
    for person in &mut people {
        person.balance = grant;
        person.start_balance = grant;
        books.mint(LedgerKind::StarterGrant, grant)?;
    }
    let opening_supply = Coins::from_centi(books.supply);
    let _ = books.take_flows();
    Ok(Prepared {
        people,
        shops,
        books,
        opening_supply,
        indices,
        city,
        home,
        demand,
        day_cover: day_cover(bundle),
    })
}

fn check_ids(bundle: &CompiledBundle, file: &ScenarioFile) -> Result<(), EconomyStubError> {
    let professions = &bundle.bundle().professions.list;
    let known = |id: &str| professions.iter().any(|row| row.id == id);
    for id in file
        .filler_professions
        .iter()
        .chain(file.probes.iter().map(|probe| &probe.profession))
    {
        if !known(id) {
            return Err(scenario_msg(format!("unknown profession {id}")));
        }
    }
    for shop in &file.businesses {
        if bundle
            .bundle()
            .businesses
            .categories
            .get(&shop.category)
            .is_none()
        {
            return Err(scenario_msg(format!("unknown category {}", shop.category)));
        }
    }
    Ok(())
}

fn build_people(file: &ScenarioFile) -> Result<Vec<Person>, EconomyStubError> {
    let mut people = Vec::new();
    let mut next_id = 1_u128;
    for probe in &file.probes {
        people.push(new_person(
            next_id,
            &probe.profession,
            probe.housing,
            Some(probe.id.clone()),
        ));
        next_id = next_id
            .checked_add(1)
            .ok_or_else(|| failed_msg("too many avatars"))?;
    }
    for index in 0..file.filler_count {
        let slot = usize::try_from(index).map_err(|_| failed_msg("filler index overflow"))?;
        let profession = &file.filler_professions[slot % file.filler_professions.len()];
        let housing = file.filler_housing[slot % file.filler_housing.len()];
        people.push(new_person(next_id, profession, housing, None));
        next_id = next_id
            .checked_add(1)
            .ok_or_else(|| failed_msg("too many avatars"))?;
    }
    Ok(people)
}

fn new_person(id: u128, profession: &str, housing: Housing, probe_id: Option<String>) -> Person {
    Person {
        probe_id,
        account_id: AccountId::from_uuid(Uuid::from_u128(id)),
        profession: profession.to_owned(),
        housing,
        hours_worked: 0,
        balance: Coins::ZERO,
        start_balance: Coins::ZERO,
        needs: Needs {
            food: 100.0,
            rest: 100.0,
            fun: 100.0,
        },
        wage_today: 0,
        living_today: 0,
        ate_today: false,
    }
}

fn build_shops(
    bundle: &CompiledBundle,
    file: &ScenarioFile,
    people: &[Person],
) -> Result<Vec<Shop>, EconomyStubError> {
    if file.businesses.is_empty() {
        return Ok(Vec::new());
    }
    let owners: Vec<usize> = people
        .iter()
        .enumerate()
        .filter(|(_, person)| person.probe_id.is_none())
        .map(|(index, _)| index)
        .collect();
    if owners.is_empty() {
        return Err(scenario_msg("a business needs a filler owner"));
    }
    let cfg = &bundle.bundle().businesses;
    let mut shops = Vec::new();
    for (index, spec) in file.businesses.iter().enumerate() {
        let row = cfg
            .categories
            .get(&spec.category)
            .ok_or_else(|| scenario_msg(format!("unknown category {}", spec.category)))?;
        let category_kind = BusinessCategory::from_str(&spec.category)
            .map_err(|_| scenario_msg(format!("unknown category {}", spec.category)))?;
        let capacity = business::capacity(spec.area_m2, &spec.category, cfg).map_err(failed)?;
        let price_mult = business::price_multiplier(spec.price, cfg);
        let ticket = price_of(row.base_ticket)?;
        let plot = commercial_plot(index, spec.area_m2, spec.condition, category_kind)?;
        let facts = business_facts(
            category_kind,
            spec.staff,
            capacity,
            price_mult,
            spec.price,
            0.0,
            false,
        );
        let quality = business::quality(&facts, &plot, bundle).map_err(failed)?;
        let scored = business_facts(
            category_kind,
            spec.staff,
            capacity,
            price_mult,
            spec.price,
            quality,
            false,
        );
        let attractiveness = demand::attractiveness(&scored, bundle).map_err(failed)?;
        let npc = business_facts(
            category_kind,
            0.0,
            1.0,
            1.0,
            PriceLevel::Standard,
            cfg.npc_filler.npc_quality,
            true,
        );
        let npc_attractiveness = demand::attractiveness(&npc, bundle).map_err(failed)?;
        shops.push(Shop {
            owner: owners[index % owners.len()],
            category: spec.category.clone(),
            category_kind,
            area_m2: spec.area_m2,
            staff: spec.staff,
            hours: spec.hours,
            condition: spec.condition,
            capacity,
            attractiveness,
            npc_attractiveness,
            price_mult,
            ticket,
            stock_ratio: row.stock_ratio,
            value: Coins::ZERO,
            upkeep_hour: Coins::ZERO,
            property_tax_day: Coins::ZERO,
            profit_today: 0,
        });
    }
    Ok(shops)
}

fn business_facts(
    category: BusinessCategory,
    staff: f64,
    capacity: f64,
    price_mult: f64,
    price: PriceLevel,
    quality: f64,
    is_npc: bool,
) -> BusinessFacts {
    BusinessFacts {
        category,
        quality,
        price_mult,
        staff,
        capacity,
        distance_m: if is_npc { 400.0 } else { 0.0 },
        is_npc,
        regular_share: 0.0,
        price_level: price,
    }
}

fn home_plot(area: f64) -> Result<PlotFacts, EconomyStubError> {
    Ok(blank_plot(
        plot_id("w1001")?,
        area,
        PlotKind::Residential,
        1.0,
        None,
        false,
    ))
}

fn commercial_plot(
    index: usize,
    area: f64,
    condition: f64,
    category: BusinessCategory,
) -> Result<PlotFacts, EconomyStubError> {
    let number = 3_000_usize
        .checked_add(index)
        .ok_or_else(|| failed_msg("shop index overflow"))?;
    Ok(blank_plot(
        plot_id(&format!("w{number}"))?,
        area,
        PlotKind::Commercial,
        condition,
        Some(category),
        true,
    ))
}

fn blank_plot(
    plot_id: PlotId,
    area: f64,
    kind: PlotKind,
    condition: f64,
    category: Option<BusinessCategory>,
    player_operated: bool,
) -> PlotFacts {
    PlotFacts {
        plot_id,
        area_m2: area,
        height_m: 6.0,
        levels: 1.0,
        kind,
        condition,
        damage: 0.0,
        floors_added: 0.0,
        quality_level: 0.0,
        slope_deg: 0.0,
        distance_to_center_km: 2.0,
        lon: 19.05,
        lat: 47.5,
        business_category: category,
        player_operated,
    }
}

fn plot_id(text: &str) -> Result<PlotId, EconomyStubError> {
    PlotId::new(text).map_err(|_| failed_msg("invalid plot id"))
}

fn city_facts(
    bundle: &CompiledBundle,
    file: &ScenarioFile,
    members: usize,
    indices: Indices,
) -> CityFacts {
    let taxes = &bundle.bundle().economy.default_taxes;
    CityFacts {
        population: file.population,
        area_km2: file.area_km2,
        members: f64::from(u32::try_from(members).unwrap_or(u32::MAX)),
        price_index: indices.price_index,
        wage_index: indices.wage_index,
        vacancy_rate: file.vacancy_rate,
        property_tax_rate: taxes.property_rate_per_year,
        sales_tax_rate: taxes.sales_rate,
        country: file.country.trim().to_ascii_uppercase(),
        utc_offset_secs: file.utc_offset_secs,
    }
}

fn refresh_shop_values(
    bundle: &CompiledBundle,
    reality: &RealitySnapshot,
    city: &CityFacts,
    shops: &mut [Shop],
) -> Result<(), EconomyStubError> {
    let upkeep_rate = bundle.bundle().economy.upkeep_per_year_of_value;
    for (index, shop) in shops.iter_mut().enumerate() {
        let plot = commercial_plot(index, shop.area_m2, shop.condition, shop.category_kind)?;
        shop.value = value::plot_value(&plot, city, reality, bundle).map_err(failed)?;
        shop.upkeep_hour =
            util::scale_price(shop.value, upkeep_rate / f64::from(util::HOURS_PER_YEAR))
                .map_err(failed)?;
        let tax_hour =
            tax::property_tax_per_hour(shop.value, city.property_tax_rate).map_err(failed)?;
        shop.property_tax_day = util::scale_price(tax_hour, 24.0).map_err(failed)?;
    }
    Ok(())
}

fn cache_demand(
    bundle: &CompiledBundle,
    reality: &RealitySnapshot,
    file: &ScenarioFile,
    city: &CityFacts,
    weather: &WeatherSample,
    shops: &[Shop],
) -> Result<BTreeMap<(String, u8), f64>, EconomyStubError> {
    let date = start_date(file)?;
    let mut map = BTreeMap::new();
    for shop in shops {
        for local in 0..24_u8 {
            let key = (shop.category.clone(), local);
            if map.contains_key(&key) {
                continue;
            }
            let hour = routine::hour_facts(date, local, &city.country, &bundle.bundle().routine);
            let customers =
                demand::category_demand(&shop.category, city, reality, &hour, weather, bundle)
                    .map_err(failed)?;
            map.insert(key, customers);
        }
    }
    Ok(map)
}

fn starter_grant(bundle: &CompiledBundle) -> Result<Coins, EconomyStubError> {
    bundle
        .bundle()
        .economy
        .starter_grant_coins()
        .map_err(|err| failed(util::map_money(err)))
}

fn day_cover(bundle: &CompiledBundle) -> NeedPoints {
    // 16 awake hours: the shipped sleep window is 23:00–07:00.
    const AWAKE_HOURS: f64 = 16.0;
    let decay = bundle.bundle().needs.decay_per_hour;
    NeedPoints {
        food: decay.food * AWAKE_HOURS,
        rest: decay.rest * AWAKE_HOURS,
        fun: decay.fun * AWAKE_HOURS,
    }
}

fn start_date(file: &ScenarioFile) -> Result<NaiveDate, EconomyStubError> {
    NaiveDate::parse_from_str(&file.start_date, "%Y-%m-%d")
        .map_err(|_| scenario_msg("start_date must be YYYY-MM-DD"))
}

fn price_of(coins: f64) -> Result<Coins, EconomyStubError> {
    util::coins_price(coins).map_err(failed)
}

impl ScenarioWeather {
    fn to_sample(&self) -> WeatherSample {
        let wind = if self.wind_ms.is_finite() {
            self.wind_ms.max(0.0)
        } else {
            0.0
        };
        WeatherSample {
            cloud: finite_or(self.cloud, 0.0),
            precip_mm_h: finite_or(self.precip_mm_h, 0.0).max(0.0),
            precip_type: self.precip_type,
            temp_c: finite_or(self.temp_c, 0.0),
            wind_u_ms: wind,
            wind_v_ms: 0.0,
            wind_ms: wind,
            thunder: finite_or(self.thunder, 0.0).max(0.0),
            vis_m: finite_or(self.vis_m, 0.0).max(0.0),
        }
    }
}

fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

struct DayRates {
    unit_rent: Coins,
    home_upkeep_hour: Coins,
    home_tax_day: Coins,
    home_food: Coins,
    cafe_ticket: Coins,
}

#[derive(Default)]
struct DayFlow {
    demand: BTreeMap<String, f64>,
    npc: BTreeMap<String, f64>,
}

impl DayFlow {
    fn add(&mut self, category: &str, demand: f64, npc: f64) {
        *self.demand.entry(category.to_owned()).or_default() += demand;
        *self.npc.entry(category.to_owned()).or_default() += npc;
    }

    fn shares(&self) -> BTreeMap<String, f64> {
        let mut out = BTreeMap::new();
        for id in Categories::ids() {
            let demand = self.demand.get(*id).copied().unwrap_or(0.0);
            let npc = self.npc.get(*id).copied().unwrap_or(0.0);
            let share = if demand > 1e-6 {
                (npc / demand).clamp(0.0, 1.0)
            } else {
                1.0
            };
            out.insert(String::from(*id), share);
        }
        out
    }
}

fn simulate_day(
    bundle: &CompiledBundle,
    reality: &RealitySnapshot,
    file: &ScenarioFile,
    prepared: &mut Prepared,
    day: u32,
) -> Result<SimDay, EconomyStubError> {
    let date = day_date(file, day)?;
    prepared.city.price_index = prepared.indices.price_index;
    prepared.city.wage_index = prepared.indices.wage_index;
    refresh_shop_values(bundle, reality, &prepared.city, &mut prepared.shops)?;
    for shop in &mut prepared.shops {
        shop.profit_today = 0;
    }
    for person in &mut prepared.people {
        person.wage_today = 0;
        person.living_today = 0;
        person.ate_today = false;
    }
    let rates = home_rates(bundle, reality, prepared)?;
    let mut flow = DayFlow::default();
    for local in 0..24_u8 {
        run_clock(bundle, reality, prepared, date, local, &rates, &mut flow)?;
        prepared.indices = indices::advance_indices(prepared.indices, reality, 1);
    }
    if file.sink_filler_surplus {
        sink_fillers(prepared)?;
    }
    Ok(finish_day(prepared, day, &flow))
}

fn day_date(file: &ScenarioFile, day: u32) -> Result<NaiveDate, EconomyStubError> {
    let start = start_date(file)?;
    let offset =
        TimeDelta::try_days(i64::from(day)).ok_or_else(|| failed_msg("day offset overflow"))?;
    start
        .checked_add_signed(offset)
        .ok_or_else(|| failed_msg("day offset overflow"))
}

fn home_rates(
    bundle: &CompiledBundle,
    reality: &RealitySnapshot,
    prepared: &Prepared,
) -> Result<DayRates, EconomyStubError> {
    let home_value =
        value::plot_value(&prepared.home, &prepared.city, reality, bundle).map_err(failed)?;
    let building_rent = value::rent_per_day(home_value, bundle).map_err(failed)?;
    let unit_rent =
        value::unit_rent_per_day(building_rent, &prepared.home, &bundle.bundle().housing)
            .map_err(failed)?;
    let upkeep_rate = bundle.bundle().economy.upkeep_per_year_of_value;
    let home_upkeep_hour =
        util::scale_price(home_value, upkeep_rate / f64::from(util::HOURS_PER_YEAR))
            .map_err(failed)?;
    let tax_hour =
        tax::property_tax_per_hour(home_value, prepared.city.property_tax_rate).map_err(failed)?;
    let home_tax_day = util::scale_price(tax_hour, 24.0).map_err(failed)?;
    Ok(DayRates {
        unit_rent,
        home_upkeep_hour,
        home_tax_day,
        home_food: home_food(reality)?,
        cafe_ticket: cafe_ticket(bundle)?,
    })
}

fn home_food(reality: &RealitySnapshot) -> Result<Coins, EconomyStubError> {
    let share = reality.coicop_shares.get("01").copied().unwrap_or(0.0);
    price_of(reality.consumption_pc_ppp_per_day * share)
}

fn cafe_ticket(bundle: &CompiledBundle) -> Result<Coins, EconomyStubError> {
    let category = bundle
        .bundle()
        .businesses
        .categories
        .get("cafe")
        .ok_or_else(|| failed_msg("missing cafe category"))?;
    price_of(category.base_ticket)
}

fn run_clock(
    bundle: &CompiledBundle,
    reality: &RealitySnapshot,
    prepared: &mut Prepared,
    date: NaiveDate,
    local: u8,
    rates: &DayRates,
    flow: &mut DayFlow,
) -> Result<(), EconomyStubError> {
    let facts = routine::hour_facts(
        date,
        local,
        &prepared.city.country,
        &bundle.bundle().routine,
    );
    for index in 0..prepared.people.len() {
        charge_home(prepared, index, local, rates)?;
        live_hour(bundle, reality, prepared, index, facts, rates)?;
    }
    if local == 0 {
        charge_shop_tax(prepared);
    }
    trade_all(bundle, reality, prepared, local, flow)
}

fn charge_home(
    prepared: &mut Prepared,
    index: usize,
    local: u8,
    rates: &DayRates,
) -> Result<(), EconomyStubError> {
    match prepared.people[index].housing {
        Housing::Homeless => Ok(()),
        Housing::Renter => {
            if local == 0 {
                pay_living(prepared, index, rates.unit_rent, LedgerKind::Rent)?;
            }
            Ok(())
        }
        Housing::Owner => {
            pay_living(prepared, index, rates.home_upkeep_hour, LedgerKind::Upkeep)?;
            if local == 0 {
                let _ = debit(&mut prepared.people[index].balance, rates.home_tax_day);
            }
            Ok(())
        }
    }
}

fn pay_living(
    prepared: &mut Prepared,
    index: usize,
    amount: Coins,
    kind: LedgerKind,
) -> Result<(), EconomyStubError> {
    let paid = debit(&mut prepared.people[index].balance, amount);
    if paid.centi() > 0 {
        prepared.books.burn(kind, paid)?;
        prepared.people[index].living_today = prepared.people[index]
            .living_today
            .saturating_add(paid.centi());
    }
    Ok(())
}

fn live_hour(
    bundle: &CompiledBundle,
    reality: &RealitySnapshot,
    prepared: &mut Prepared,
    index: usize,
    facts: HourFacts,
    rates: &DayRates,
) -> Result<(), EconomyStubError> {
    let housing = prepared.people[index].housing;
    let activity = routine::activity_on(&facts, &bundle.bundle().routine);
    let needs_cfg = &bundle.bundle().needs;
    if activity == ActivityKind::Sleep {
        let needs = prepared.people[index].needs;
        prepared.people[index].needs = needs::decay(needs, 1.0, true, housing, needs_cfg);
        return Ok(());
    }
    let needs = prepared.people[index].needs;
    prepared.people[index].needs = needs::decay(needs, 1.0, false, housing, needs_cfg);
    if activity == ActivityKind::Breakfast && !prepared.people[index].ate_today {
        eat(bundle, prepared, index, rates)?;
    }
    let work = &bundle.bundle().professions.work_hours;
    if is_work_hour(facts, work.start, work.end, &work.days) {
        // The breakfast basket prepaid this shift. Restoring a full awake
        // day after the one-hour decay keeps the wage at full needs.
        let needs = prepared.people[index].needs;
        prepared.people[index].needs = needs::restore(needs, &prepared.day_cover);
        pay_wage(bundle, reality, prepared, index)?;
    }
    Ok(())
}

fn is_work_hour(hour: HourFacts, start: u8, end: u8, days: &[u8]) -> bool {
    if hour.is_holiday || !days.contains(&hour.weekday) || start == end {
        return false;
    }
    if start < end {
        hour.local >= start && hour.local < end
    } else {
        hour.local >= start || hour.local < end
    }
}

fn eat(
    bundle: &CompiledBundle,
    prepared: &mut Prepared,
    index: usize,
    rates: &DayRates,
) -> Result<(), EconomyStubError> {
    let paid_home = debit(&mut prepared.people[index].balance, rates.home_food);
    if paid_home.centi() > 0 {
        prepared.books.burn(LedgerKind::NpcPurchase, paid_home)?;
        prepared.people[index].living_today = prepared.people[index]
            .living_today
            .saturating_add(paid_home.centi());
    }
    let paid_cafe = debit(&mut prepared.people[index].balance, rates.cafe_ticket);
    if paid_cafe.centi() > 0 {
        prepared.books.burn(LedgerKind::NpcPurchase, paid_cafe)?;
        prepared.people[index].living_today = prepared.people[index]
            .living_today
            .saturating_add(paid_cafe.centi());
    }
    prepared.people[index].ate_today = true;
    if paid_home.centi() > 0 || paid_cafe.centi() > 0 {
        let needs = prepared.people[index].needs;
        prepared.people[index].needs = needs::restore(needs, &prepared.day_cover);
    } else {
        let soup = NeedPoints {
            food: bundle.bundle().needs.soup_kitchen.food_restore,
            rest: 0.0,
            fun: 0.0,
        };
        let needs = prepared.people[index].needs;
        prepared.people[index].needs = needs::restore(needs, &soup);
    }
    Ok(())
}

fn pay_wage(
    bundle: &CompiledBundle,
    reality: &RealitySnapshot,
    prepared: &mut Prepared,
    index: usize,
) -> Result<(), EconomyStubError> {
    let cfg = &bundle.bundle().professions;
    let hours = prepared.people[index].hours_worked;
    let seniority = wages::seniority_for_hours(hours, cfg);
    let mult = seniority_mult(seniority, cfg);
    let mut productivity = {
        let avatar = avatar_of(&prepared.people[index], mult);
        needs::productivity(&avatar, bundle).map_err(failed)?
    };
    if prepared.people[index].housing == Housing::Homeless {
        productivity *= bundle.bundle().housing.homeless.productivity_mult;
    }
    if !productivity.is_finite() {
        return Err(failed_msg("non-finite productivity"));
    }
    let profession = prepared.people[index].profession.clone();
    let wage = wages::hourly_wage(
        &profession,
        seniority,
        reality,
        prepared.indices.wage_index,
        productivity,
        cfg,
    )
    .map_err(failed)?;
    credit(&mut prepared.people[index].balance, wage)?;
    prepared.books.mint(LedgerKind::Wage, wage)?;
    prepared.people[index].wage_today = prepared.people[index]
        .wage_today
        .saturating_add(wage.centi());
    prepared.people[index].hours_worked = prepared.people[index].hours_worked.saturating_add(1);
    Ok(())
}

fn seniority_mult(seniority: Seniority, cfg: &crate::config::ProfessionsConfig) -> f64 {
    match seniority {
        Seniority::Junior => cfg.seniority.junior.mult,
        Seniority::Regular => cfg.seniority.regular.mult,
        Seniority::Senior => cfg.seniority.senior.mult,
    }
}

fn avatar_of(person: &Person, seniority_mult: f64) -> AvatarFacts {
    AvatarFacts {
        account_id: person.account_id,
        needs: person.needs,
        traits: Traits::default(),
        seniority_mult,
        housing: person.housing,
        budget_left: person.balance.as_coins_f64(),
        hobbies: Vec::new(),
        profession: person.profession.clone(),
    }
}

fn charge_shop_tax(prepared: &mut Prepared) {
    for index in 0..prepared.shops.len() {
        let tax_due = prepared.shops[index].property_tax_day;
        let owner = prepared.shops[index].owner;
        let _ = debit(&mut prepared.people[owner].balance, tax_due);
        prepared.shops[index].profit_today = prepared.shops[index]
            .profit_today
            .saturating_sub(tax_due.centi());
    }
}

fn trade_all(
    bundle: &CompiledBundle,
    reality: &RealitySnapshot,
    prepared: &mut Prepared,
    local: u8,
    flow: &mut DayFlow,
) -> Result<(), EconomyStubError> {
    let categories = shop_categories(&prepared.shops);
    for category in categories {
        trade_category(bundle, reality, prepared, &category, local, flow)?;
    }
    Ok(())
}

fn shop_categories(shops: &[Shop]) -> Vec<String> {
    let mut ids = Vec::new();
    for shop in shops {
        if !ids.iter().any(|id: &String| id == &shop.category) {
            ids.push(shop.category.clone());
        }
    }
    ids
}

fn trade_category(
    bundle: &CompiledBundle,
    reality: &RealitySnapshot,
    prepared: &mut Prepared,
    category: &str,
    local: u8,
    flow: &mut DayFlow,
) -> Result<(), EconomyStubError> {
    let demand = prepared
        .demand
        .get(&(category.to_owned(), local))
        .copied()
        .unwrap_or(0.0);
    let open = open_shops(bundle, prepared, category, local);
    charge_closed(bundle, prepared, category, local)?;
    if open.is_empty() {
        flow.add(category, demand, demand);
        return Ok(());
    }
    let player_cap: f64 = open
        .iter()
        .map(|index| prepared.shops[*index].capacity)
        .sum();
    let cfg = &bundle.bundle().businesses;
    let npc_cap = demand::npc_capacity(demand, player_cap, cfg);
    let npc_attr = prepared.shops[open[0]].npc_attractiveness;
    let mut comps = Vec::with_capacity(open.len().saturating_add(1));
    for index in &open {
        let shop = &prepared.shops[*index];
        comps.push(Competitor {
            capacity: shop.capacity,
            attractiveness: shop.attractiveness,
            is_npc: false,
        });
    }
    comps.push(Competitor {
        capacity: npc_cap,
        attractiveness: npc_attr,
        is_npc: true,
    });
    let split = demand::allocate(demand, &comps, cfg);
    let npc_customers = split.last().copied().unwrap_or(0.0);
    for (nth, index) in open.into_iter().enumerate() {
        let customers = split.get(nth).copied().unwrap_or(0.0);
        apply_open(bundle, reality, prepared, index, customers)?;
    }
    flow.add(category, demand, npc_customers);
    Ok(())
}

fn open_shops(
    bundle: &CompiledBundle,
    prepared: &Prepared,
    category: &str,
    local: u8,
) -> Vec<usize> {
    let cfg = &bundle.bundle().businesses;
    prepared
        .shops
        .iter()
        .enumerate()
        .filter(|(_, shop)| shop.category == category && business::is_open(shop.hours, local, cfg))
        .map(|(index, _)| index)
        .collect()
}

fn charge_closed(
    bundle: &CompiledBundle,
    prepared: &mut Prepared,
    category: &str,
    local: u8,
) -> Result<(), EconomyStubError> {
    let closed: Vec<usize> = prepared
        .shops
        .iter()
        .enumerate()
        .filter(|(_, shop)| {
            shop.category == category
                && !business::is_open(shop.hours, local, &bundle.bundle().businesses)
        })
        .map(|(index, _)| index)
        .collect();
    for index in closed {
        let upkeep = prepared.shops[index].upkeep_hour;
        let owner = prepared.shops[index].owner;
        prepared.books.burn(LedgerKind::Upkeep, upkeep)?;
        let _ = debit(&mut prepared.people[owner].balance, upkeep);
        prepared.shops[index].profit_today = prepared.shops[index]
            .profit_today
            .saturating_sub(upkeep.centi());
    }
    Ok(())
}

fn apply_open(
    bundle: &CompiledBundle,
    reality: &RealitySnapshot,
    prepared: &mut Prepared,
    index: usize,
    customers: f64,
) -> Result<(), EconomyStubError> {
    let ticket = prepared.shops[index].ticket;
    let price_mult = prepared.shops[index].price_mult;
    let stock_ratio = prepared.shops[index].stock_ratio;
    let staff = prepared.shops[index].staff;
    let upkeep = prepared.shops[index].upkeep_hour;
    let owner = prepared.shops[index].owner;
    let sales_rate = prepared.city.sales_tax_rate;
    let fallback = &bundle.bundle().businesses.staff_wage_profession_fallback;
    let staff_wage = wages::hourly_wage(
        fallback,
        Seniority::Regular,
        reality,
        prepared.indices.wage_index,
        1.0,
        &bundle.bundle().professions,
    )
    .map_err(failed)?;
    let result = business::hour_result(
        customers,
        ticket,
        price_mult,
        stock_ratio,
        staff,
        staff_wage,
        upkeep,
        sales_rate,
    )
    .map_err(failed)?;
    prepared
        .books
        .mint(LedgerKind::NpcSaleRevenue, result.revenue)?;
    prepared
        .books
        .burn(LedgerKind::StockCost, result.stock_cost)?;
    prepared
        .books
        .burn(LedgerKind::StaffWage, result.staff_cost)?;
    prepared.books.burn(LedgerKind::Upkeep, result.upkeep)?;
    credit(&mut prepared.people[owner].balance, result.revenue)?;
    let _ = debit(&mut prepared.people[owner].balance, result.stock_cost);
    let _ = debit(&mut prepared.people[owner].balance, result.staff_cost);
    let _ = debit(&mut prepared.people[owner].balance, result.upkeep);
    let _ = debit(&mut prepared.people[owner].balance, result.sales_tax);
    prepared.shops[index].profit_today = prepared.shops[index]
        .profit_today
        .saturating_add(result.profit.centi());
    Ok(())
}

fn sink_fillers(prepared: &mut Prepared) -> Result<(), EconomyStubError> {
    for index in 0..prepared.people.len() {
        if prepared.people[index].probe_id.is_some() {
            continue;
        }
        let surplus = prepared.people[index]
            .wage_today
            .saturating_sub(prepared.people[index].living_today);
        if surplus <= 0 {
            continue;
        }
        let paid = debit(
            &mut prepared.people[index].balance,
            Coins::from_centi(surplus),
        );
        if paid.centi() > 0 {
            prepared.books.burn(LedgerKind::NpcPurchase, paid)?;
        }
    }
    Ok(())
}

fn finish_day(prepared: &mut Prepared, day: u32, flow: &DayFlow) -> SimDay {
    let (minted_by_kind, burned_by_kind) = prepared.books.take_flows();
    let profits: Vec<i64> = prepared
        .shops
        .iter()
        .map(|shop| shop.profit_today)
        .collect();
    let balances: Vec<i64> = prepared
        .people
        .iter()
        .map(|person| person.balance.centi())
        .collect();
    let npc_share = flow.shares();
    let npc_share_min = share_min(&npc_share);
    let (homeless, renters, owners) = housing_counts(&prepared.people);
    let profit_min = profits.iter().copied().min().unwrap_or(0);
    let profit_max = profits.iter().copied().max().unwrap_or(0);
    let profit_p50 = median_centi(profits);
    SimDay {
        index: day.saturating_add(1),
        supply: Coins::from_centi(prepared.books.supply),
        minted: Coins::from_centi(sum_map(&minted_by_kind)),
        burned: Coins::from_centi(sum_map(&burned_by_kind)),
        median_balance: Coins::from_centi(median_centi(balances)),
        business_profit_min: Coins::from_centi(profit_min),
        business_profit_p50: Coins::from_centi(profit_p50),
        business_profit_max: Coins::from_centi(profit_max),
        npc_share,
        npc_share_min,
        homeless,
        renters,
        owners,
        minted_by_kind,
        burned_by_kind,
    }
}

fn finish_probes(people: &[Person]) -> Vec<ProbeReport> {
    people
        .iter()
        .filter_map(|person| {
            person.probe_id.as_ref().map(|id| ProbeReport {
                id: id.clone(),
                profession: person.profession.clone(),
                housing: person.housing,
                start_balance: person.start_balance,
                end_balance: person.balance,
            })
        })
        .collect()
}

fn housing_counts(people: &[Person]) -> (u32, u32, u32) {
    let mut homeless = 0_u32;
    let mut renters = 0_u32;
    let mut owners = 0_u32;
    for person in people {
        match person.housing {
            Housing::Homeless => homeless += 1,
            Housing::Renter => renters += 1,
            Housing::Owner => owners += 1,
        }
    }
    (homeless, renters, owners)
}

fn median_centi(mut values: Vec<i64>) -> i64 {
    if values.is_empty() {
        return 0;
    }
    values.sort_unstable();
    values[(values.len() - 1) / 2]
}

fn share_min(shares: &BTreeMap<String, f64>) -> f64 {
    shares.values().copied().fold(1.0, f64::min)
}

fn sum_map(map: &BTreeMap<String, i64>) -> i64 {
    map.values().copied().fold(0, i64::saturating_add)
}

fn check_supply(day: u32, prev: i64, next: i64, max_drift: f64) -> Result<(), EconomyStubError> {
    let ratio = drift_ratio(prev, next);
    if ratio > max_drift {
        return Err(EconomyStubError::Bounds(format!(
            "day {day} supply drift {ratio:.4} exceeds {max_drift:.4}"
        )));
    }
    Ok(())
}

fn check_shares(
    day: u32,
    prev: &BTreeMap<String, f64>,
    current: &BTreeMap<String, f64>,
    max_drop: f64,
) -> Result<(), EconomyStubError> {
    for (category, share) in current {
        let Some(before) = prev.get(category) else {
            continue;
        };
        let drop = before - share;
        if drop > max_drop + 1e-9 {
            return Err(EconomyStubError::Bounds(format!(
                "day {day} npc share {category} dropped by {drop:.4}"
            )));
        }
    }
    Ok(())
}

#[allow(clippy::cast_precision_loss)]
fn drift_ratio(prev: i64, next: i64) -> f64 {
    let base = prev.abs().max(1);
    let delta = (i128::from(next) - i128::from(prev)).unsigned_abs();
    (delta as f64) / (base as f64)
}

#[derive(Default)]
struct Books {
    supply: i64,
    minted: BTreeMap<String, i64>,
    burned: BTreeMap<String, i64>,
}

impl Books {
    fn mint(&mut self, kind: LedgerKind, amount: Coins) -> Result<(), EconomyStubError> {
        self.add(kind, amount, true)
    }

    fn burn(&mut self, kind: LedgerKind, amount: Coins) -> Result<(), EconomyStubError> {
        self.add(kind, amount, false)
    }

    fn add(&mut self, kind: LedgerKind, amount: Coins, mint: bool) -> Result<(), EconomyStubError> {
        let centi = amount.centi();
        if centi == 0 {
            return Ok(());
        }
        if centi < 0 {
            return Err(failed_msg("negative ledger amount"));
        }
        if mint {
            self.supply = self
                .supply
                .checked_add(centi)
                .ok_or_else(|| failed_msg("coin supply overflow"))?;
            add_kind(&mut self.minted, kind, centi)?;
        } else {
            self.supply = self
                .supply
                .checked_sub(centi)
                .ok_or_else(|| failed_msg("coin supply overflow"))?;
            add_kind(&mut self.burned, kind, centi)?;
        }
        Ok(())
    }

    fn take_flows(&mut self) -> (BTreeMap<String, i64>, BTreeMap<String, i64>) {
        (
            std::mem::take(&mut self.minted),
            std::mem::take(&mut self.burned),
        )
    }
}

fn add_kind(
    map: &mut BTreeMap<String, i64>,
    kind: LedgerKind,
    centi: i64,
) -> Result<(), EconomyStubError> {
    let entry = map.entry(String::from(kind.as_str())).or_default();
    *entry = entry
        .checked_add(centi)
        .ok_or_else(|| failed_msg("coin amount overflow"))?;
    Ok(())
}

fn credit(balance: &mut Coins, amount: Coins) -> Result<(), EconomyStubError> {
    if amount.centi() < 0 {
        return Err(failed_msg("negative credit"));
    }
    *balance = balance
        .checked_add(amount)
        .map_err(|_| failed_msg("coin amount overflow"))?;
    Ok(())
}

fn debit(balance: &mut Coins, amount: Coins) -> Coins {
    if amount.centi() <= 0 || balance.centi() <= 0 {
        return Coins::ZERO;
    }
    if balance.centi() >= amount.centi() {
        match balance.checked_sub(amount) {
            Ok(left) => {
                *balance = left;
                amount
            }
            Err(_) => Coins::ZERO,
        }
    } else {
        let paid = *balance;
        *balance = Coins::ZERO;
        paid
    }
}

fn fmt_coins(centi: i64) -> String {
    let negative = centi < 0;
    let abs = centi.unsigned_abs();
    let text = format!("{}.{:02}", abs / 100, abs % 100);
    if negative { format!("-{text}") } else { text }
}

fn fmt_kinds(map: &BTreeMap<String, i64>) -> String {
    let parts: Vec<String> = map
        .iter()
        .filter(|(_, value)| **value != 0)
        .map(|(kind, value)| format!("{kind} {}", fmt_coins(*value)))
        .collect();
    if parts.is_empty() {
        String::from("none")
    } else {
        parts.join(", ")
    }
}

fn fmt_shares(map: &BTreeMap<String, f64>) -> String {
    let parts: Vec<String> = map
        .iter()
        .map(|(category, share)| format!("{category} {share:.4}"))
        .collect();
    if parts.is_empty() {
        String::from("none")
    } else {
        parts.join(", ")
    }
}
