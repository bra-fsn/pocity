//! Shared fixtures for the `economy_*` integration tests.
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::OnceLock;

use terra_core::cel::CompiledBundle;
use terra_core::config::Bundle;
use terra_core::domain::{
    AccountId, BusinessCategory, Housing, Needs, PlotId, PlotKind, PriceLevel, Traits,
};
use terra_core::economy::inputs::{AvatarFacts, BusinessFacts, CityFacts, PlotFacts};
use terra_core::reality::RealitySnapshot;
use uuid::Uuid;

/// Repository `config/` directory.
pub fn config_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config")
}

/// The repository bundle, compiled once per test binary.
pub fn bundle() -> &'static CompiledBundle {
    static BUNDLE: OnceLock<CompiledBundle> = OnceLock::new();
    BUNDLE.get_or_init(|| {
        let loaded = Bundle::load_dir(config_dir()).expect("load repo config");
        CompiledBundle::compile(&loaded).expect("compile repo config")
    })
}

/// The fixed Hungary snapshot from the config contract.
pub fn hu() -> RealitySnapshot {
    RealitySnapshot::sample()
}

/// Budapest city aggregates, indexes at 1.
pub fn budapest() -> CityFacts {
    CityFacts {
        population: Some(1_686_000.0),
        area_km2: 525.2,
        members: 40.0,
        price_index: 1.0,
        wage_index: 1.0,
        vacancy_rate: 0.05,
        property_tax_rate: 0.006,
        sales_tax_rate: 0.08,
        country: "HU".to_owned(),
        utc_offset_secs: 3600,
    }
}

/// A one-level plot of `area_m2` with full condition.
pub fn plot(id: &str, kind: PlotKind, area_m2: f64) -> PlotFacts {
    PlotFacts {
        plot_id: PlotId::new(id).expect("plot id"),
        area_m2,
        height_m: 6.0,
        levels: 1.0,
        kind,
        condition: 1.0,
        damage: 0.0,
        floors_added: 0.0,
        quality_level: 0.0,
        slope_deg: 0.0,
        distance_to_center_km: 2.0,
        lon: 19.04,
        lat: 47.5,
        business_category: None,
        player_operated: false,
    }
}

/// An avatar with the given needs.
pub fn avatar(seed: u128, needs: Needs, housing: Housing) -> AvatarFacts {
    AvatarFacts {
        account_id: AccountId::from_uuid(Uuid::from_u128(seed)),
        needs,
        traits: Traits::default(),
        seniority_mult: 0.8,
        housing,
        budget_left: 50.0,
        hobbies: vec![terra_core::domain::Hobby::Food],
        profession: "barista".to_owned(),
    }
}

/// Full needs.
pub fn full_needs() -> Needs {
    Needs {
        food: 100.0,
        rest: 100.0,
        fun: 100.0,
    }
}

/// A standard café as the attractiveness formula sees it.
pub fn cafe_facts() -> BusinessFacts {
    BusinessFacts {
        category: BusinessCategory::Cafe,
        quality: 1.0,
        price_mult: 1.0,
        staff: 3.0,
        capacity: 16.8,
        distance_m: 300.0,
        is_npc: false,
        regular_share: 0.1,
        price_level: PriceLevel::Standard,
    }
}
