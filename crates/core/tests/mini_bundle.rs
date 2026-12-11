//! The checked-in mini bundle proves validation without waiting for `config/`.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use terra_core::config::{Bundle, RulesConfig};
use terra_core::domain::HazardKind;

fn mini_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mini")
}

#[test]
fn mini_bundle_accepts_office_and_zero_hazard_radius() {
    let bundle = Bundle::load_dir(mini_dir()).expect("mini bundle loads");
    assert!(
        bundle
            .professions
            .list
            .iter()
            .any(|profession| profession.workplaces.iter().any(|place| place == "office")),
        "office is a workplace"
    );
    assert!((bundle.hazards.radius_km.get(HazardKind::Drought) - 0.0).abs() < f64::EPSILON);
    assert!(
        !bundle
            .hazards
            .radius_km
            .damages_buildings(HazardKind::Drought)
    );
    bundle.validate().expect("mini bundle validates");
    let public = bundle.public_view();
    assert_eq!(public.features.version, bundle.features.version);
    let rendered = bundle.to_merged_pretty().expect("render");
    assert!(rendered.contains("\"office\""));
    let bytes = bundle.to_kv_vec().expect("kv");
    let round = Bundle::from_kv_slice(&bytes).expect("parse kv");
    assert_eq!(round.version, bundle.version);
}

#[test]
fn unknown_config_key_is_rejected() {
    let yaml = "version: 1\nmax_build_slope_deg: 8.0\nextra: 1\n";
    let error = serde_yaml::from_str::<RulesConfig>(yaml).expect_err("unknown key");
    let message = error.to_string();
    assert!(
        message.contains("extra") || message.contains("unknown"),
        "{message}"
    );
}

#[test]
fn schema_check_reports_a_failing_document() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let root = PathBuf::from("/tmp/terrastead-t04").join(format!("schema-{nanos}"));
    let schema_dir = root.join("schema");
    fs::create_dir_all(&schema_dir).expect("schema dir");
    let mini = mini_dir();
    for stem in Bundle::file_stems() {
        fs::copy(
            mini.join(format!("{stem}.yaml")),
            root.join(format!("{stem}.yaml")),
        )
        .expect("copy yaml");
        let schema = if *stem == "rules" {
            r#"{"type":"number"}"#
        } else {
            "true"
        };
        fs::write(schema_dir.join(format!("{stem}.schema.json")), schema).expect("schema");
    }
    let error = terra_core::config::check_schemas(&root).expect_err("rules schema fails");
    let message = error.to_string();
    assert!(message.contains("rules"), "{message}");
    fs::remove_dir_all(&root).ok();
}
