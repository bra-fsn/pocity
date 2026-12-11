//! Rule modules that need no randomness: wages, tax, bank, bankruptcy,
//! travel, bond, civic, business, needs formulas.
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
use economy_common::{avatar, bundle, cafe_facts, full_needs, hu, plot};
use serde_json::json;
use terra_core::domain::{
    ActivityKind, Coins, Familiarity, Housing, Lever, Mood, Needs, OpeningHours, PlotKind,
    PriceLevel, Seniority, TravelMode,
};
use terra_core::economy::EconomyError;
use terra_core::economy::bank::{deposit_interest_per_hour, mortgage_offer};
use terra_core::economy::bankruptcy::{PropertyFinance, Transition, next_state};
use terra_core::economy::bond::{familiarity_level, friendship_level, passport_complete};
use terra_core::economy::business::{
    capacity, hint, hour_result, is_open, price_multiplier, quality,
};
use terra_core::economy::civic::{council_size, election_dates, validate_lever};
use terra_core::economy::hazard::{insurance_premium_per_day, repair_cost};
use terra_core::economy::needs::{mood, productivity};
use terra_core::economy::routine::activity_at;
use terra_core::economy::tax::{property_tax_per_hour, sales_tax};
use terra_core::economy::travel::{haversine_km, quote};
use terra_core::economy::wages::{hourly_wage, min_wage, seniority_for_hours};

#[test]
fn junior_barista_wage_matches_the_balance_doc() {
    let cfg = &bundle().bundle().professions;
    let wage = hourly_wage("barista", Seniority::Junior, &hu(), 1.0, 1.0, cfg).unwrap();
    assert_eq!(wage, Coins::from_centi(960)); // 12 * 0.8
    let senior = hourly_wage("barista", Seniority::Senior, &hu(), 1.0, 1.0, cfg).unwrap();
    assert_eq!(senior, Coins::from_centi(1560));
    let scaled = hourly_wage("barista", Seniority::Junior, &hu(), 1.5, 0.5, cfg).unwrap();
    assert_eq!(scaled, Coins::from_centi(720));
    assert!(matches!(
        hourly_wage("astronaut", Seniority::Junior, &hu(), 1.0, 1.0, cfg),
        Err(EconomyError::Invalid(_))
    ));
    let mut missing = hu();
    missing.wages_ppp_per_hour.clear();
    assert!(matches!(
        hourly_wage("barista", Seniority::Junior, &missing, 1.0, 1.0, cfg),
        Err(EconomyError::MissingReality(_))
    ));
    assert!(matches!(
        hourly_wage("barista", Seniority::Junior, &hu(), f64::NAN, 1.0, cfg),
        Err(EconomyError::NonFinite)
    ));
    assert!(matches!(
        hourly_wage("barista", Seniority::Junior, &hu(), -1.0, 1.0, cfg),
        Err(EconomyError::NegativePrice)
    ));
}

#[test]
fn seniority_bands_follow_hours() {
    let cfg = &bundle().bundle().professions;
    assert_eq!(seniority_for_hours(0, cfg), Seniority::Junior);
    assert_eq!(seniority_for_hours(159, cfg), Seniority::Junior);
    assert_eq!(seniority_for_hours(160, cfg), Seniority::Regular);
    assert_eq!(seniority_for_hours(799, cfg), Seniority::Regular);
    assert_eq!(seniority_for_hours(800, cfg), Seniority::Senior);
    assert_eq!(min_wage(&hu(), 2.0).unwrap(), Coins::from_centi(1420));
}

#[test]
fn productivity_and_mood_follow_needs() {
    let full = avatar(1, full_needs(), Housing::Renter);
    assert!((productivity(&full, bundle()).unwrap() - 1.0).abs() < 1e-9);
    let empty = avatar(
        1,
        Needs {
            food: 0.0,
            rest: 0.0,
            fun: 0.0,
        },
        Housing::Renter,
    );
    assert!((productivity(&empty, bundle()).unwrap() - 0.4).abs() < 1e-9);
    // The last mood rule always matches, so mood never errors.
    for food in [0.0_f32, 30.0, 60.0, 100.0] {
        let a = avatar(
            1,
            Needs {
                food,
                rest: food,
                fun: food,
            },
            Housing::Renter,
        );
        let _: Mood = mood(&a, bundle()).unwrap();
    }
}

#[test]
fn schedule_blocks_follow_the_routine() {
    let cfg = &bundle().bundle().routine;
    assert_eq!(activity_at(8, 1, cfg), ActivityKind::Breakfast);
    assert_eq!(activity_at(10, 3, cfg), ActivityKind::Work);
    assert_eq!(activity_at(12, 3, cfg), ActivityKind::Lunch);
    assert_eq!(activity_at(18, 2, cfg), ActivityKind::Hobby);
    assert_eq!(activity_at(21, 5, cfg), ActivityKind::Dinner);
    assert_eq!(activity_at(0, 4, cfg), ActivityKind::Sleep);
    assert_eq!(activity_at(23, 4, cfg), ActivityKind::Sleep);
    assert_eq!(activity_at(10, 6, cfg), ActivityKind::Breakfast);
    assert_eq!(activity_at(16, 7, cfg), ActivityKind::Shopping);
}

#[test]
fn taxes_are_per_hour_and_per_sale() {
    // 365 * 24 hours of 0.6% a year returns the annual tax within rounding.
    let value = Coins::from_centi(1_000_000_000_000);
    let hour = property_tax_per_hour(value, 0.006).unwrap();
    let year = hour.centi() as f64 * 8760.0;
    assert!(
        (year - 6_000_000_000.0).abs() / 6_000_000_000.0 < 0.001,
        "{year}"
    );
    assert_eq!(
        sales_tax(Coins::from_centi(10_000), 0.08).unwrap(),
        Coins::from_centi(800)
    );
    assert!(sales_tax(Coins::from_centi(10_000), -0.1).is_err());
    assert!(property_tax_per_hour(value, f64::NAN).is_err());
}

#[test]
fn mortgage_is_an_annuity_and_deposits_compound() {
    let value = Coins::from_centi(100_000_000);
    let offer = mortgage_offer(value, &hu(), bundle()).unwrap();
    let rules = &bundle().bundle().bank.mortgage;
    assert_eq!(
        offer.max_principal.centi(),
        (1_000_000.0 * rules.ltv * 100.0).round() as i64
    );
    let total_paid = offer.payment_per_day.as_coins_f64() * f64::from(rules.term_days);
    // Interest makes the total exceed the principal, but not absurdly.
    assert!(total_paid > offer.max_principal.as_coins_f64());
    assert!(total_paid < offer.max_principal.as_coins_f64() * 3.0);
    let hourly = deposit_interest_per_hour(Coins::from_centi(100_000_000), 0.05).unwrap();
    let year = hourly.centi() as f64 * 8760.0;
    assert!((year - 5_000_000.0).abs() / 5_000_000.0 < 0.03, "{year}");
    assert_eq!(deposit_interest_per_hour(value, -0.1).unwrap(), Coins::ZERO);
    assert_eq!(
        deposit_interest_per_hour(Coins::ZERO, 0.1).unwrap(),
        Coins::ZERO
    );
}

#[test]
fn bankruptcy_state_machine_walks_the_timeline() {
    let cfg = &bundle().bundle().economy;
    let t0 = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let days = |d: u32| TimeDelta::try_days(i64::from(d)).unwrap();
    let mut s = PropertyFinance {
        bankrupt: false,
        arrears: Coins::ZERO,
        arrears_since: None,
        bankrupt_since: None,
        value: Coins::from_centi(10_000_000),
    };
    assert_eq!(next_state(s, t0, cfg), Transition::None);
    s.arrears = Coins::from_centi(500);
    s.arrears_since = Some(t0);
    let grace = cfg.bankruptcy.grace_days;
    assert_eq!(
        next_state(
            s,
            t0 + days(grace) - TimeDelta::try_seconds(1).unwrap(),
            cfg
        ),
        Transition::Warn {
            grace_until: t0 + days(grace)
        }
    );
    let fire = Coins::from_centi(10_000_000)
        .checked_mul_f64(cfg.bankruptcy.fire_sale_ratio)
        .unwrap();
    assert_eq!(
        next_state(s, t0 + days(grace), cfg),
        Transition::GoBankrupt {
            fire_sale_price: fire
        }
    );
    s.bankrupt = true;
    s.bankrupt_since = Some(t0);
    let reset = cfg.bankruptcy.reset_after_days;
    assert_eq!(
        next_state(
            s,
            t0 + days(reset) - TimeDelta::try_seconds(1).unwrap(),
            cfg
        ),
        Transition::None
    );
    assert_eq!(
        next_state(s, t0 + days(reset), cfg),
        Transition::Demolish { price: fire }
    );
    // A fresh arrears row without a timestamp warns, it does not skip grace.
    s.bankrupt = false;
    s.arrears_since = None;
    assert!(matches!(next_state(s, t0, cfg), Transition::Warn { .. }));
}

#[test]
fn travel_quotes_drop_flight_when_short() {
    let cfg = &bundle().bundle().travel;
    let budapest = (19.04, 47.5);
    let vienna = (16.37, 48.21);
    let near = (19.05, 47.51);
    let km = haversine_km(budapest, vienna).unwrap();
    assert!((km - 215.0).abs() < 10.0, "{km}");
    let short = quote(budapest, near, cfg).unwrap();
    assert!(short.iter().all(|q| q.mode != TravelMode::Flight));
    assert_eq!(short[0].mode, TravelMode::Walk);
    assert_eq!(short[0].fare, Coins::ZERO);
    let far = quote(budapest, (2.35, 48.85), cfg).unwrap();
    assert!(far.iter().any(|q| q.mode == TravelMode::Flight));
    let bus = far.iter().find(|q| q.mode == TravelMode::Bus).unwrap();
    let train = far.iter().find(|q| q.mode == TravelMode::Train).unwrap();
    assert!(train.duration_real_s < bus.duration_real_s);
    // duration = km / kmh * 3600 / speedup
    let d = haversine_km(budapest, (2.35, 48.85)).unwrap();
    assert!((bus.duration_real_s - d / 60.0 * 3600.0 / cfg.speedup).abs() < 1e-6);
    assert_eq!(haversine_km(budapest, budapest).unwrap(), 0.0);
    assert!(haversine_km((f64::NAN, 0.0), budapest).is_err());
}

#[test]
fn bond_levels_follow_thresholds() {
    let cfg = &bundle().bundle().bond;
    assert_eq!(familiarity_level(0, cfg), Familiarity::New);
    assert_eq!(familiarity_level(3, cfg), Familiarity::Known);
    assert_eq!(familiarity_level(10, cfg), Familiarity::Regular);
    assert_eq!(familiarity_level(25, cfg), Familiarity::Favourite);
    assert_eq!(friendship_level(2, cfg), 0);
    assert_eq!(friendship_level(3, cfg), 1);
    assert_eq!(friendship_level(10, cfg), 2);
    let all: Vec<&str> = cfg.passport.stamps.iter().map(String::as_str).collect();
    assert!(all.len() > 6);
    assert!(passport_complete(all.iter().copied(), cfg));
    assert!(!passport_complete(all.iter().copied().skip(1), cfg));
    assert!(!passport_complete(["cafe"], cfg));
    assert!(passport_complete(all.iter().copied().chain(["extra"]), cfg));
}

#[test]
fn civic_council_levers_and_elections() {
    let b = bundle();
    assert_eq!(council_size(0.0, b).unwrap(), 3);
    assert_eq!(council_size(100.0, b).unwrap(), 5);
    assert_eq!(council_size(1_000_000.0, b).unwrap(), 15);
    let cfg_bundle = terra_core::config::Bundle::load_dir(economy_common::config_dir()).unwrap();
    let ok = |l, v: serde_json::Value| validate_lever(l, &v, &cfg_bundle);
    assert!(ok(Lever::PropertyTaxRate, json!(0.01)).is_ok());
    assert!(ok(Lever::PropertyTaxRate, json!(0.5)).is_err());
    assert!(ok(Lever::PropertyTaxRate, json!("x")).is_err());
    assert!(ok(Lever::SalesTaxRate, json!(-0.01)).is_err());
    assert!(ok(Lever::InactivityN, json!(5)).is_ok());
    assert!(ok(Lever::InactivityN, json!(1)).is_err());
    assert!(ok(Lever::InactivityN, json!(5.5)).is_err());
    assert!(
        ok(
            Lever::Budget,
            json!({"parks": 0.2, "roads": 0.5, "buses": 0.3})
        )
        .is_ok()
    );
    assert!(
        ok(
            Lever::Budget,
            json!({"parks": 0.2, "roads": 0.5, "buses": 0.5})
        )
        .is_err()
    );
    assert!(ok(Lever::Budget, json!({"parks": 1.0})).is_err());
    assert!(ok(Lever::Zoning, json!(["cafe", "bar"])).is_ok());
    assert!(ok(Lever::Zoning, json!(["spaceport"])).is_err());
    let civic = &b.bundle().civic;
    let d = election_dates("HU", 2026, civic).unwrap();
    assert_eq!(
        d.election_day,
        NaiveDate::from_ymd_opt(2026, 10, 1).unwrap()
    );
    // Plan 14: the calendar date is the day voting closes.
    assert!(d.notice_start < d.candidacy_start && d.candidacy_start < d.voting_start);
    assert!(d.voting_start < d.election_day);
    assert_eq!(d.voting_end + chrono::Days::new(1), d.election_day);
    let fallback = election_dates("ZZ", 2026, civic).unwrap();
    assert!(fallback.voting_end >= fallback.voting_start);
    assert!(fallback.election_day > d.election_day);
}

#[test]
fn cafe_economics_and_hours() {
    let cfg = &bundle().bundle().businesses;
    assert!((capacity(120.0, "cafe", cfg).unwrap() - 16.8).abs() < 1e-9);
    assert!(capacity(120.0, "nope", cfg).is_err());
    assert!(capacity(-1.0, "cafe", cfg).is_err());
    // BALANCE.md: 126 customers at 6.00, 30% stock, 8% tax.
    let r = hour_result(
        126.0,
        Coins::from_centi(600),
        1.0,
        0.30,
        3.0,
        Coins::from_centi(1200),
        Coins::from_centi(1678),
        0.08,
    )
    .unwrap();
    assert_eq!(r.revenue, Coins::from_centi(75_600));
    assert_eq!(r.stock_cost, Coins::from_centi(22_680));
    assert_eq!(r.sales_tax, Coins::from_centi(6_048));
    assert_eq!(r.staff_cost, Coins::from_centi(3_600));
    assert_eq!(r.profit.centi(), 75_600 - 22_680 - 6_048 - 3_600 - 1_678);
    assert!(
        hour_result(
            -1.0,
            Coins::ZERO,
            1.0,
            0.3,
            0.0,
            Coins::ZERO,
            Coins::ZERO,
            0.1
        )
        .is_err()
    );
    assert!(is_open(OpeningHours::Day, 8, cfg));
    assert!(!is_open(OpeningHours::Day, 17, cfg));
    assert!(is_open(OpeningHours::Late, 1, cfg), "late crosses midnight");
    assert!(is_open(OpeningHours::Late, 20, cfg));
    assert!(!is_open(OpeningHours::Late, 10, cfg));
    assert!(price_multiplier(PriceLevel::Budget, cfg) < price_multiplier(PriceLevel::Premium, cfg));
}

#[test]
fn quality_and_hint_follow_staffing() {
    let p = plot("w1", PlotKind::Commercial, 120.0);
    let full = cafe_facts();
    let q_full = quality(&full, &p, bundle()).unwrap();
    assert!((q_full - 1.0).abs() < 1e-9, "{q_full}");
    let mut thin = cafe_facts();
    thin.staff = 1.0;
    let q_thin = quality(&thin, &p, bundle()).unwrap();
    assert!((q_thin - 0.646).abs() < 0.01, "{q_thin}");
    let (key, params) = hint(&thin, &[], bundle()).unwrap().expect("a hint");
    assert!(key.starts_with("biz.hint."));
    assert!(params.contains_key("staff"));
}

#[test]
fn insurance_and_repairs_scale_with_value() {
    let v = Coins::from_centi(100_000_000);
    let p = insurance_premium_per_day(v, 0.004, bundle()).unwrap();
    // 1,000,000 * 0.004 * 0.3 * 1.3 / 365
    assert!((p.as_coins_f64() - 1_000_000.0 * 0.004 * 0.39 / 365.0).abs() < 0.01);
    assert!(insurance_premium_per_day(v, f64::NAN, bundle()).is_err());
    let r = repair_cost(v, 0.5, bundle()).unwrap();
    assert_eq!(r.centi(), 30_000_000); // 1,000,000 * 0.5 * 0.6
    assert!(repair_cost(v, -0.1, bundle()).is_err());
}
