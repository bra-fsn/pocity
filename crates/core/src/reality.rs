//! Typed reality snapshot (`game.reality_snapshots.data`).
//!
//! Field names and units match the JSON object in the config contract.
//! CEL sees the same numbers, as doubles. Money-like fields are already
//! in PPP coins (or coin rates), not centi-coins.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::cel::{CelTree, Ctx, ValueMap};

/// One country's economic and hazard baseline, written by the reality service.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealitySnapshot {
    /// Calendar year the series refers to.
    pub data_year: i32,
    /// Local currency units per international dollar.
    pub ppp_factor: f64,
    /// PPP divided by the market exchange rate.
    pub price_level_ratio: f64,
    /// Annual CPI growth used to compound `price_index`.
    pub cpi_rate: f64,
    /// Annual wage growth used to compound `wage_index`.
    pub wage_growth_rate: f64,
    /// GDP per capita, PPP international dollars.
    pub gdp_pc_ppp: f64,
    /// Household final consumption per person per day, PPP dollars.
    pub consumption_pc_ppp_per_day: f64,
    /// Central-bank policy rate, as a fraction.
    pub policy_rate: f64,
    /// Statutory minimum wage, PPP dollars per hour.
    pub min_wage_ppp_per_hour: f64,
    /// Mean wage by ISCO major group (`"1"` … `"9"`), PPP dollars per hour.
    pub wages_ppp_per_hour: BTreeMap<String, f64>,
    /// Household budget shares by COICOP division (`"01"` … `"12"`).
    pub coicop_shares: BTreeMap<String, f64>,
    /// Annual damaging-event probability per building, by hazard kind.
    pub hazard_rates: BTreeMap<String, f64>,
    /// Provenance string per field, for example `worldbank:PA.NUS.PPP:2025`.
    pub sources: BTreeMap<String, String>,
    /// Fields filled from a regional or default fallback.
    pub fallbacks: Vec<String>,
}

impl RealitySnapshot {
    /// The Hungary sample published in the config contract.
    #[must_use]
    pub fn sample() -> Self {
        Self {
            data_year: 2025,
            ppp_factor: 197.3,
            price_level_ratio: 0.53,
            cpi_rate: 0.042,
            wage_growth_rate: 0.061,
            gdp_pc_ppp: 45_200.0,
            consumption_pc_ppp_per_day: 61.0,
            policy_rate: 0.065,
            min_wage_ppp_per_hour: 7.1,
            wages_ppp_per_hour: BTreeMap::from([
                (String::from("1"), 38.0),
                (String::from("2"), 31.0),
                (String::from("3"), 22.0),
                (String::from("4"), 16.0),
                (String::from("5"), 12.0),
                (String::from("6"), 10.0),
                (String::from("7"), 14.0),
                (String::from("8"), 13.0),
                (String::from("9"), 9.0),
            ]),
            coicop_shares: BTreeMap::from([
                (String::from("01"), 0.17),
                (String::from("02"), 0.05),
                (String::from("03"), 0.04),
                (String::from("04"), 0.22),
                (String::from("05"), 0.05),
                (String::from("06"), 0.04),
                (String::from("07"), 0.13),
                (String::from("08"), 0.03),
                (String::from("09"), 0.08),
                (String::from("10"), 0.01),
                (String::from("11"), 0.08),
                (String::from("12"), 0.10),
            ]),
            hazard_rates: BTreeMap::from([
                (String::from("flood"), 0.004),
                (String::from("earthquake"), 0.001),
                (String::from("fire"), 0.002),
                (String::from("storm"), 0.003),
            ]),
            sources: BTreeMap::from([(
                String::from("ppp_factor"),
                String::from("worldbank:PA.NUS.PPP:2025"),
            )]),
            fallbacks: vec![String::from("wages_ppp_per_hour")],
        }
    }

    /// A CEL context whose only variable is `reality`.
    #[must_use]
    pub fn to_cel(&self) -> Ctx {
        Ctx::new().obj_map("reality", self.cel_map())
    }

    /// The `reality` object bound into CEL, with every numeric field as a double.
    #[must_use]
    pub fn cel_map(&self) -> ValueMap {
        let mut fields = ValueMap::new();
        fields.insert("data_year".to_owned(), cel_num(f64::from(self.data_year)));
        fields.insert("ppp_factor".to_owned(), cel_num(self.ppp_factor));
        fields.insert(
            "price_level_ratio".to_owned(),
            cel_num(self.price_level_ratio),
        );
        fields.insert("cpi_rate".to_owned(), cel_num(self.cpi_rate));
        fields.insert(
            "wage_growth_rate".to_owned(),
            cel_num(self.wage_growth_rate),
        );
        fields.insert("gdp_pc_ppp".to_owned(), cel_num(self.gdp_pc_ppp));
        fields.insert(
            "consumption_pc_ppp_per_day".to_owned(),
            cel_num(self.consumption_pc_ppp_per_day),
        );
        fields.insert("policy_rate".to_owned(), cel_num(self.policy_rate));
        fields.insert(
            "min_wage_ppp_per_hour".to_owned(),
            cel_num(self.min_wage_ppp_per_hour),
        );
        fields.insert(
            "wages_ppp_per_hour".to_owned(),
            cel_num_map(&self.wages_ppp_per_hour),
        );
        fields.insert("coicop_shares".to_owned(), cel_num_map(&self.coicop_shares));
        fields.insert("hazard_rates".to_owned(), cel_num_map(&self.hazard_rates));
        fields.insert("sources".to_owned(), cel_str_map(&self.sources));
        fields.insert("fallbacks".to_owned(), cel_str_list(&self.fallbacks));
        fields
    }
}

fn cel_num(value: f64) -> CelTree {
    CelTree::Num(value)
}

fn cel_num_map(values: &BTreeMap<String, f64>) -> CelTree {
    let mut map = ValueMap::new();
    for (key, value) in values {
        map.insert(key.clone(), CelTree::Num(*value));
    }
    CelTree::Map(map)
}

fn cel_str_map(values: &BTreeMap<String, String>) -> CelTree {
    let mut map = ValueMap::new();
    for (key, value) in values {
        map.insert(key.clone(), CelTree::Str(value.clone()));
    }
    CelTree::Map(map)
}

fn cel_str_list(values: &[String]) -> CelTree {
    CelTree::List(values.iter().cloned().map(CelTree::Str).collect())
}
