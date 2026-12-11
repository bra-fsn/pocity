//! Reads weather frames from the local object store (`S3_*`, floci).
//!
//! `cargo test -p terra-tick --test weather_live -- --ignored` with `S3_ENDPOINT`
//! pointing at the stack. Frames go under the scratch prefix `wxtest/`, never `wx/`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{TimeZone, Utc};
use object_store::{ObjectStoreExt, PutPayload, path::Path};
use terra_core::economy::weather::WeatherFrame;
use terra_tick::weather::{WeatherCache, world_bucket};

const PREFIX: &str = "wxtest";

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../core/tests/economy_fixtures")
        .join(name);
    std::fs::read(path).expect("fixture")
}

#[tokio::test]
#[ignore = "needs S3_* on the local object store"]
async fn frames_are_decoded_sampled_blended_and_degrade_to_clear() {
    let store = world_bucket().expect("S3_ENDPOINT and S3_BUCKET_WORLD");
    let (a, b) = (fixture("a.png"), fixture("b.png"));
    let put = |key: String, bytes: Vec<u8>| {
        let store = store.clone();
        async move {
            store
                .put(&Path::from(key), PutPayload::from(bytes))
                .await
                .expect("put");
        }
    };
    // Step 06Z is (a, b); step 07Z swaps the images so the blend is visible.
    put(format!("{PREFIX}/c1/2026-12-10T06Z/a.png"), a.clone()).await;
    put(format!("{PREFIX}/c1/2026-12-10T06Z/b.png"), b.clone()).await;
    put(format!("{PREFIX}/c1/2026-12-10T07Z/a.png"), b.clone()).await;
    put(format!("{PREFIX}/c1/2026-12-10T07Z/b.png"), a.clone()).await;
    put(
        format!("{PREFIX}/latest.json"),
        br#"{"cycle":"c1","steps":["2026-12-10T06Z","2026-12-10T07Z"],"grid":{"w":1440,"h":721}}"#
            .to_vec(),
    )
    .await;

    let first = WeatherFrame::decode(&a, &b).expect("frame 06");
    let second = WeatherFrame::decode(&b, &a).expect("frame 07");
    let (lon, lat) = (19.04, 47.5);
    let cache = WeatherCache::with_prefix(PREFIX);

    let six = Utc
        .with_ymd_and_hms(2026, 12, 10, 6, 0, 0)
        .single()
        .unwrap();
    let got = cache.get(six, lon, lat, Some(&store)).await;
    assert_eq!(
        got,
        first.sample(lon, lat),
        "on a step the frame is used as is"
    );

    let half = Utc
        .with_ymd_and_hms(2026, 12, 10, 6, 30, 0)
        .single()
        .unwrap();
    let got = cache.get(half, lon, lat, Some(&store)).await;
    let want = WeatherFrame::lerp(&first.sample(lon, lat), &second.sample(lon, lat), 0.5);
    assert_eq!(got, want, "between steps the two frames blend");

    let late = Utc
        .with_ymd_and_hms(2026, 12, 11, 3, 0, 0)
        .single()
        .unwrap();
    let got = cache.get(late, lon, lat, Some(&store)).await;
    assert_eq!(
        got,
        second.sample(lon, lat),
        "past the last step the last frame stands"
    );

    let other = cache.get(late, -73.9, 40.7, Some(&store)).await;
    assert_eq!(
        other,
        second.sample(-73.9, 40.7),
        "each city samples its own centre"
    );

    let missing = WeatherCache::with_prefix("wxtest-absent");
    let got = missing.get(six, lon, lat, Some(&store)).await;
    assert_eq!(
        got,
        terra_tick::WeatherSample::clear(),
        "no manifest degrades to clear"
    );
}
