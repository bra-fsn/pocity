//! Weather decode against the saved fixtures.
//!
//! `tests/economy_fixtures/{a,b}.png` are 1440x721 frames in the
//! `web/js/weather/codec.js` layout. Expected values were read from the PNG
//! bytes with Pillow, not through this crate: Budapest (19.0E, 47.5N) is the
//! grid cell x=796, y=170, A=(0,0,148,255), B=(128,128,0,0).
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

use terra_core::economy::inputs::WeatherSample;
use terra_core::economy::weather::{WeatherFrame, decode_precip, decode_temp, decode_vis};

fn frame() -> WeatherFrame {
    let a = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/economy_fixtures/a.png"
    ))
    .unwrap();
    let b = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/economy_fixtures/b.png"
    ))
    .unwrap();
    WeatherFrame::decode(&a, &b).expect("decode")
}

#[test]
fn budapest_sample_matches_the_known_cell() {
    let s = frame().sample(19.0, 47.5);
    assert!(s.cloud.abs() < 1e-9, "cloud {}", s.cloud);
    assert!(s.precip_mm_h.abs() < 1e-9);
    assert!(
        (s.temp_c - (148.0 / 255.0 * 100.0 - 50.0)).abs() < 1e-9,
        "temp {}",
        s.temp_c
    );
    assert!((s.temp_c - 8.039).abs() < 0.001);
    // Alpha 255 is the top of the log scale: 25 km.
    assert!((s.vis_m - 25_000.0).abs() < 1e-6, "vis {}", s.vis_m);
    // B = (128,128): 128/255*80-40 = 0.157 m/s on each axis.
    assert!((s.wind_u_ms - 0.1569).abs() < 1e-3 && (s.wind_v_ms - 0.1569).abs() < 1e-3);
    assert!((s.wind_ms - s.wind_u_ms.hypot(s.wind_v_ms)).abs() < 1e-12);
    assert_eq!(s.precip_type, 0);
    assert!(s.thunder.abs() < 1e-9);
}

#[test]
fn sampling_is_bilinear_between_cells() {
    // Cloud is 0 at x=796 and 255 at x=797 (0.25 degrees apart).
    let f = frame();
    let mid = f.sample(19.125, 47.5);
    assert!((mid.cloud - 0.5).abs() < 1e-6, "cloud {}", mid.cloud);
    let quarter = f.sample(19.0625, 47.5);
    assert!((quarter.cloud - 0.25).abs() < 1e-6);
}

#[test]
fn precip_type_is_nearest_cell() {
    // Only the (797,171) cell has type 2, which is lon 19.25, lat 47.25.
    let f = frame();
    assert_eq!(f.sample(19.25, 47.25).precip_type, 2);
    assert_eq!(f.sample(19.0, 47.5).precip_type, 0);
}

#[test]
fn longitude_wraps_and_latitude_clamps() {
    let f = frame();
    let a = f.sample(-180.0, 10.0);
    let b = f.sample(180.0, 10.0);
    assert_eq!(a, b);
    let pole = f.sample(0.0, 95.0);
    let top = f.sample(0.0, 90.0);
    assert_eq!(pole, top);
    assert!(f.sample(f64::NAN, f64::NAN).cloud.is_finite());
}

#[test]
fn log_scales_match_the_codec() {
    assert_eq!(decode_precip(0.0), 0.0);
    assert!((decode_precip(255.0) - 50.0).abs() < 1e-9);
    assert!((decode_vis(255.0) - 25_000.0).abs() < 1e-6);
    assert_eq!(decode_vis(0.0), 0.0);
    assert!((decode_temp(0.0) + 50.0).abs() < 1e-12 && (decode_temp(255.0) - 50.0).abs() < 1e-12);
    // JS: 0.1 * expm1(128/255 * ln(1+500)).
    let js = 0.1 * ((128.0_f64 / 255.0) * 501.0_f64.ln()).exp_m1();
    assert!((decode_precip(128.0) - js).abs() < 1e-12);
}

#[test]
fn decode_rejects_garbage_and_mismatched_sizes() {
    assert!(WeatherFrame::decode(b"nope", b"nope").is_err());
    let a = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/economy_fixtures/a.png"
    ))
    .unwrap();
    assert!(WeatherFrame::decode(&a, b"x").is_err());
}

#[test]
fn lerp_blends_and_clamps() {
    let a = WeatherSample::clear();
    let mut b = WeatherSample::clear();
    b.temp_c = 25.0;
    b.precip_type = 2;
    b.wind_u_ms = 10.0;
    b.wind_ms = 10.0;
    let mid = WeatherFrame::lerp(&a, &b, 0.5);
    assert!((mid.temp_c - 20.0).abs() < 1e-12);
    assert_eq!(mid.precip_type, 2);
    assert!((mid.wind_ms - 5.0).abs() < 1e-12);
    assert_eq!(WeatherFrame::lerp(&a, &b, -3.0), a);
    assert_eq!(WeatherFrame::lerp(&a, &b, f64::NAN).temp_c, a.temp_c);
    assert_eq!(WeatherFrame::lerp(&a, &b, 9.0).temp_c, b.temp_c);
}
