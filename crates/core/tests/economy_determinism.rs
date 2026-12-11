//! Same inputs, same outputs: routine picks, damage rolls, NPC state.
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

use chrono::NaiveDate;
use economy_common::{avatar, budapest, bundle, full_needs, hu, plot};
use terra_core::domain::{DailySlot, HazardKind, Housing, PlotKind};
use terra_core::economy::hazard::{HazardFacts, damage_roll};
use terra_core::economy::inputs::WeatherSample;
use terra_core::economy::npc::npc_plot_state;
use terra_core::economy::routine::{
    PlaceOption, choice_seed, daily_choice_options, hour_facts, is_holiday, pick_place,
};

fn places() -> Vec<PlaceOption> {
    [
        "cafe",
        "restaurant",
        "park",
        "bar",
        "leisure",
        "hobby",
        "groceries",
    ]
    .iter()
    .enumerate()
    .map(|(i, kind)| PlaceOption {
        kind: (*kind).to_owned(),
        distance_m: 100.0 + 150.0 * i as f64,
        indoor: *kind != "park",
        visits: u32::try_from(i).unwrap(),
    })
    .collect()
}

fn date() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 1, 7).unwrap()
}

#[test]
fn pick_place_repeats_and_depends_on_the_seed() {
    let me = avatar(7, full_needs(), Housing::Renter);
    let wx = WeatherSample::clear();
    let seed = choice_seed(me.account_id, date(), DailySlot::Morning);
    let first = pick_place(&places(), &me, &wx, &seed, bundle()).unwrap();
    for _ in 0..10 {
        assert_eq!(
            first,
            pick_place(&places(), &me, &wx, &seed, bundle()).unwrap()
        );
    }
    assert!(first.is_some());
    // Different slots or dates spread across more than one place over many days.
    let mut seen = std::collections::BTreeSet::new();
    for d in 0..40 {
        let day = date() + chrono::TimeDelta::try_days(d).unwrap();
        let s = choice_seed(me.account_id, day, DailySlot::Evening);
        seen.insert(pick_place(&places(), &me, &wx, &s, bundle()).unwrap());
    }
    assert!(seen.len() > 1);
    assert_ne!(
        choice_seed(me.account_id, date(), DailySlot::Morning),
        choice_seed(me.account_id, date(), DailySlot::Evening)
    );
}

#[test]
fn pick_place_handles_empty_input() {
    let me = avatar(7, full_needs(), Housing::Renter);
    let seed = [0_u8; 32];
    assert_eq!(
        pick_place(&[], &me, &WeatherSample::clear(), &seed, bundle()).unwrap(),
        None
    );
}

#[test]
fn rain_pushes_picks_indoors() {
    let me = avatar(11, full_needs(), Housing::Renter);
    let mut rain = WeatherSample::clear();
    rain.precip_mm_h = 6.0;
    rain.precip_type = 1;
    rain.temp_c = 8.0;
    let mut outdoor = 0;
    let mut outdoor_dry = 0;
    for d in 0..200 {
        let day = date() + chrono::TimeDelta::try_days(d).unwrap();
        let s = choice_seed(me.account_id, day, DailySlot::Evening);
        let wet = pick_place(&places(), &me, &rain, &s, bundle())
            .unwrap()
            .unwrap();
        let dry = pick_place(&places(), &me, &WeatherSample::clear(), &s, bundle())
            .unwrap()
            .unwrap();
        outdoor += usize::from(!places()[wet].indoor);
        outdoor_dry += usize::from(!places()[dry].indoor);
    }
    assert!(outdoor <= outdoor_dry, "rain {outdoor} dry {outdoor_dry}");
}

#[test]
fn daily_options_are_distinct_stable_and_bounded() {
    let me = avatar(9, full_needs(), Housing::Owner);
    let wx = WeatherSample::clear();
    let run =
        || daily_choice_options(&places(), &me, &wx, date(), DailySlot::Morning, bundle()).unwrap();
    let a = run();
    assert_eq!(a, run());
    assert_eq!(a.len(), 3);
    let set: std::collections::BTreeSet<_> = a.iter().collect();
    assert_eq!(set.len(), a.len());
    assert!(a.iter().all(|i| *i < places().len()));
    let few = &places()[..2];
    let two = daily_choice_options(few, &me, &wx, date(), DailySlot::Morning, bundle()).unwrap();
    assert_eq!(two.len(), 2);
}

#[test]
fn holidays_come_from_routine_config_per_country() {
    let cfg = &bundle().bundle().routine;
    let new_year = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
    assert!(is_holiday("HU", new_year, cfg));
    assert!(is_holiday(
        "HU",
        NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
        cfg
    ));
    assert!(!is_holiday(
        "HU",
        NaiveDate::from_ymd_opt(2026, 3, 16).unwrap(),
        cfg
    ));
    // 12-08 is a holiday in AT only.
    let dec8 = NaiveDate::from_ymd_opt(2026, 12, 8).unwrap();
    assert!(is_holiday("AT", dec8, cfg));
    assert!(!is_holiday("HU", dec8, cfg));
    let facts = hour_facts(NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(), 10, "HU", cfg);
    assert!(facts.is_holiday);
    assert_eq!(facts.weekday, 7); // Sunday
}

fn quake(id: &str, distance_km: f64) -> HazardFacts {
    HazardFacts {
        event_id: id.to_owned(),
        kind: HazardKind::Earthquake,
        severity: 0.9,
        distance_km,
    }
}

#[test]
fn damage_roll_is_deterministic_per_event_and_plot() {
    let p = plot("w500", PlotKind::Residential, 200.0);
    let ev = quake("usgs:us7000abcd", 1.0);
    let first = damage_roll(&ev, &p, bundle()).unwrap();
    for _ in 0..5 {
        assert_eq!(first, damage_roll(&ev, &p, bundle()).unwrap());
    }
    // Over many plots a close, severe quake hits some and misses some.
    let mut hits = 0;
    for i in 0..400 {
        let p = plot(&format!("w{}", 600 + i), PlotKind::Residential, 200.0);
        if let Some(d) = damage_roll(&ev, &p, bundle()).unwrap() {
            assert!((0.05..=0.9).contains(&d));
            hits += 1;
        }
    }
    assert!(hits > 100 && hits < 400, "hits {hits}");
}

#[test]
fn damage_probability_falls_with_distance_and_zero_radius_means_none() {
    let count = |distance: f64| {
        (0..400)
            .filter(|i| {
                let p = plot(&format!("w{}", 900 + i), PlotKind::Residential, 100.0);
                damage_roll(&quake("e1", distance), &p, bundle())
                    .unwrap()
                    .is_some()
            })
            .count()
    };
    assert!(count(1.0) > count(80.0));
    let drought = HazardFacts {
        event_id: "d1".to_owned(),
        kind: HazardKind::Drought,
        severity: 1.0,
        distance_km: 0.0,
    };
    for i in 0..50 {
        let p = plot(&format!("w{}", 100 + i), PlotKind::Residential, 100.0);
        assert_eq!(damage_roll(&drought, &p, bundle()).unwrap(), None);
    }
}

#[test]
fn npc_state_repeats_for_the_same_day() {
    let p = plot("w4242", PlotKind::Mixed, 500.0);
    let a = npc_plot_state(&p, &budapest(), &hu(), date(), bundle()).unwrap();
    let b = npc_plot_state(&p, &budapest(), &hu(), date(), bundle()).unwrap();
    assert_eq!(a, b);
}
