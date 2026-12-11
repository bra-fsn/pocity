//! Plot value, quote, NPC state and rental-unit rules against the repo config.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod economy_common;

use chrono::{NaiveDate, TimeDelta, TimeZone, Utc};
use economy_common::{budapest, bundle, hu, plot};
use proptest::prelude::*;
use terra_core::domain::{Coins, NpcOwner, PlotKind};
use terra_core::economy::EconomyError;
use terra_core::economy::npc::{npc_plot_state, npc_vacant_units};
use terra_core::economy::value::{
    self, p2p_band, plot_value, quote, rent_per_day, transfer_tax, unit_rent_per_day,
    units_in_building,
};

fn snapshot<T: serde::Serialize>(name: &str, value: &T) {
    insta::with_settings!({snapshot_path => "economy_snapshots", prepend_module_to_snapshot => false}, {
        insta::assert_yaml_snapshot!(name, value);
    });
}

#[test]
fn budapest_commercial_1000_m2_value_is_in_a_sane_range() {
    let plot = plot("w1", PlotKind::Commercial, 1000.0);
    let value = plot_value(&plot, &budapest(), &hu(), bundle()).expect("value");
    let coins = value.as_coins_f64();
    // BALANCE.md: 3644.95 coins/m2 * 1000 * 1.4 = 5,102,930.
    assert!(
        (4_000_000.0..=6_500_000.0).contains(&coins),
        "commercial value {coins}"
    );
    let residential = plot_value(
        &self::plot("w2", PlotKind::Residential, 1000.0),
        &budapest(),
        &hu(),
        bundle(),
    )
    .expect("residential");
    assert!(value > residential, "commercial must beat residential");
}

#[test]
fn golden_value_rent_quote_snapshot() {
    let now = Utc.with_ymd_and_hms(2026, 1, 20, 12, 0, 0).unwrap();
    let plot = plot("w1", PlotKind::Commercial, 1000.0);
    let v = plot_value(&plot, &budapest(), &hu(), bundle()).expect("value");
    let rent = rent_per_day(v, bundle()).expect("rent");
    let fresh = quote(v, None, now, bundle()).expect("quote");
    let quick = quote(
        v,
        Some(now - TimeDelta::try_days(1).unwrap()),
        now,
        bundle(),
    )
    .expect("quick");
    let (low, high) = p2p_band(v, bundle()).expect("band");
    let tax = transfer_tax(v, bundle()).expect("tax");
    snapshot(
        "budapest_commercial_1000",
        &serde_json::json!({
            "value_centi": v.centi(),
            "rent_per_day_centi": rent.centi(),
            "buy_centi": fresh.buy.centi(),
            "sell_back_centi": fresh.sell_back.centi(),
            "quick_sell_back_centi": quick.sell_back.centi(),
            "p2p_low_centi": low.centi(),
            "p2p_high_centi": high.centi(),
            "transfer_tax_centi": tax.centi(),
        }),
    );
}

#[test]
fn quick_resale_pays_less_than_the_normal_buy_back() {
    let now = Utc.with_ymd_and_hms(2026, 3, 1, 0, 0, 0).unwrap();
    let v = Coins::from_centi(1_000_000);
    let days = i64::from(bundle().bundle().economy.npc_market.quick_resale_days);
    let quick = quote(
        v,
        Some(now - TimeDelta::try_days(days - 1).unwrap()),
        now,
        bundle(),
    )
    .unwrap();
    let normal = quote(
        v,
        Some(now - TimeDelta::try_days(days + 1).unwrap()),
        now,
        bundle(),
    )
    .unwrap();
    assert!(quick.sell_back < normal.sell_back);
    assert_eq!(quick.buy, normal.buy);
}

#[test]
fn p2p_band_brackets_value_and_tax_is_a_fraction() {
    let v = Coins::from_centi(500_000);
    let (low, high) = p2p_band(v, bundle()).unwrap();
    assert!(low < v && v < high);
    let tax = transfer_tax(v, bundle()).unwrap();
    assert!(tax.centi() > 0 && tax < v);
}

#[test]
fn rent_matches_the_balance_doc() {
    // BALANCE.md: 40 m2 flat is worth 145,798 coins and rents for 21.97/day.
    let value = plot_value(
        &plot("w3", PlotKind::Residential, 40.0),
        &budapest(),
        &hu(),
        bundle(),
    )
    .unwrap();
    assert!((value.as_coins_f64() - 145_798.0).abs() < 50.0, "{value:?}");
    let rent = rent_per_day(value, bundle()).unwrap();
    assert!((rent.as_coins_f64() - 21.97).abs() < 0.05, "{rent:?}");
}

#[test]
fn value_is_deterministic_and_rejects_nothing_for_valid_input() {
    let p = plot("w9", PlotKind::Mixed, 300.0);
    let a = plot_value(&p, &budapest(), &hu(), bundle()).unwrap();
    let b = plot_value(&p, &budapest(), &hu(), bundle()).unwrap();
    assert_eq!(a, b);
}

#[test]
fn missing_population_falls_back_to_area() {
    let mut city = budapest();
    city.population = None;
    city.area_km2 = 100.0;
    assert!((city.effective_population() - 100_000.0).abs() < 1e-9);
    city.area_km2 = 1.0e9;
    assert!((city.effective_population() - 2_000_000.0).abs() < 1e-9);
    let v = plot_value(
        &plot("w1", PlotKind::Commercial, 100.0),
        &city,
        &hu(),
        bundle(),
    )
    .unwrap();
    assert!(v.centi() > 0);
}

#[test]
fn negative_prices_are_errors() {
    assert!(matches!(
        value::unit_rent_per_day(
            Coins::from_centi(-5),
            &plot("w1", PlotKind::Residential, 100.0),
            &bundle().bundle().housing
        ),
        Err(EconomyError::NegativePrice)
    ));
    assert!(matches!(
        transfer_tax(Coins::from_centi(-500_000), bundle()),
        Err(EconomyError::NegativePrice)
    ));
}

#[test]
fn units_in_building_follows_the_domain_rule() {
    let cfg = &bundle().bundle().housing;
    let mut p = plot("w4", PlotKind::Residential, 600.0);
    p.levels = 4.0;
    let expected = (600.0_f64 * 4.0 * 0.8 / cfg.unit_area_m2).floor() as u32;
    assert_eq!(units_in_building(&p, cfg).unwrap(), expected.max(1));
    // A tiny house still has one unit; missing levels count as one.
    let mut tiny = plot("w5", PlotKind::Residential, 10.0);
    tiny.levels = 0.0;
    assert_eq!(units_in_building(&tiny, cfg).unwrap(), 1);
    // Non-residential kinds have none.
    assert_eq!(
        units_in_building(&plot("w6", PlotKind::Commercial, 600.0), cfg).unwrap(),
        0
    );
    assert!(units_in_building(&plot("w6", PlotKind::Mixed, 600.0), cfg).unwrap() >= 1);
}

#[test]
fn unit_rent_splits_building_rent_by_area() {
    let cfg = &bundle().bundle().housing;
    let mut p = plot("w4", PlotKind::Residential, 600.0);
    p.levels = 3.0;
    let building = Coins::from_centi(1_800_000);
    let unit = unit_rent_per_day(building, &p, cfg).unwrap();
    let expected = 18_000.0 * cfg.unit_area_m2 / (600.0 * 3.0);
    assert!((unit.as_coins_f64() - expected).abs() < 0.01);
}

#[test]
fn npc_state_is_deterministic_and_vacancy_changes_daily_not_hourly() {
    let mut p = plot("w123456", PlotKind::Residential, 800.0);
    p.levels = 5.0;
    let city = budapest();
    let day = NaiveDate::from_ymd_opt(2026, 2, 3).unwrap();
    let a = npc_plot_state(&p, &city, &hu(), day, bundle()).unwrap();
    let b = npc_plot_state(&p, &city, &hu(), day, bundle()).unwrap();
    assert_eq!(a, b);
    // The hour is not an input: only the date moves vacancy.
    let cfg = &bundle().bundle().housing;
    let counts: Vec<u32> = (0..60)
        .map(|d| npc_vacant_units(&p, &city, day + TimeDelta::try_days(d).unwrap(), cfg).unwrap())
        .collect();
    assert!(counts.iter().any(|c| *c != counts[0]) || counts[0] > 0);
    let units = units_in_building(&p, cfg).unwrap();
    assert!(counts.iter().all(|c| *c <= units));
    assert!((0.55..=1.0).contains(&a.condition));
    snapshot(
        "npc_state_w123456",
        &serde_json::json!({
            "owner": a.owner_type.as_str(),
            "value_centi": a.value.centi(),
            "rent_per_day_centi": a.rent_per_day.centi(),
            "condition": (a.condition * 1e6).round() / 1e6,
            "vacant_units": a.vacant_units,
            "units": units,
        }),
    );
}

#[test]
fn npc_owner_shares_roughly_match_config() {
    let city = budapest();
    let day = NaiveDate::from_ymd_opt(2026, 2, 3).unwrap();
    let mut residents = 0_u32;
    let total = 2000_u32;
    for i in 0..total {
        let p = plot(&format!("w{}", 1000 + i), PlotKind::Residential, 100.0);
        if npc_plot_state(&p, &city, &hu(), day, bundle())
            .unwrap()
            .owner_type
            == NpcOwner::Resident
        {
            residents += 1;
        }
    }
    let share = bundle().bundle().economy.npc_owner_shares.resident;
    let seen = f64::from(residents) / f64::from(total);
    assert!((seen - share).abs() < 0.05, "resident {seen} vs {share}");
}

#[test]
fn npc_business_hidden_when_a_player_operates_the_plot() {
    use terra_core::domain::BusinessCategory;
    let mut p = plot("w77", PlotKind::Commercial, 120.0);
    p.business_category = Some(BusinessCategory::Cafe);
    let day = NaiveDate::from_ymd_opt(2026, 2, 3).unwrap();
    let s = npc_plot_state(&p, &budapest(), &hu(), day, bundle()).unwrap();
    assert_eq!(s.npc_business, Some(BusinessCategory::Cafe));
    p.player_operated = true;
    let s = npc_plot_state(&p, &budapest(), &hu(), day, bundle()).unwrap();
    assert_eq!(s.npc_business, None);
}

proptest! {
    #[test]
    fn quote_sell_back_never_exceeds_buy(
        centi in 0_i64..2_000_000_000_000,
        age_days in proptest::option::of(0_i64..400),
    ) {
        let now = Utc.with_ymd_and_hms(2026, 6, 1, 0, 0, 0).unwrap();
        let acquired = age_days.map(|d| now - TimeDelta::try_days(d).unwrap());
        let q = quote(Coins::from_centi(centi), acquired, now, bundle()).unwrap();
        prop_assert!(q.sell_back <= q.buy);
        prop_assert!(q.buy.centi() >= 0 && q.sell_back.centi() >= 0);
    }

    #[test]
    fn p2p_band_is_ordered(centi in 0_i64..2_000_000_000_000) {
        let (low, high) = p2p_band(Coins::from_centi(centi), bundle()).unwrap();
        prop_assert!(low <= high);
    }
}
