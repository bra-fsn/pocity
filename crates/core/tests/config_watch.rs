//! Needs a `JetStream` server. Not part of the default test run.

use std::path::PathBuf;
use std::time::Duration;

use terra_core::config::Bundle;
use terra_core::config_watch::ConfigHandle;

#[tokio::test]
#[ignore = "needs NATS and a private KV bucket"]
async fn watch_swaps_a_valid_bundle_and_ignores_an_invalid_one() {
    let url = std::env::var("NATS_URL").expect("set NATS_URL");
    let client = async_nats::connect(url).await.expect("connect");
    let jetstream = async_nats::jetstream::new(client.clone());
    let name = format!("t04cfg{}", &uuid::Uuid::now_v7().simple().to_string()[..12]);
    let city = format!("{name}city");
    let bundles = jetstream
        .create_key_value(async_nats::jetstream::kv::Config {
            bucket: name.clone(),
            ..async_nats::jetstream::kv::Config::default()
        })
        .await
        .expect("bundle bucket");
    jetstream
        .create_key_value(async_nats::jetstream::kv::Config {
            bucket: city.clone(),
            ..async_nats::jetstream::kv::Config::default()
        })
        .await
        .expect("city bucket");

    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mini");
    let mut bundle = Bundle::load_dir(&dir).expect("mini");
    bundle.validate().expect("valid");
    bundle.set_publication(1, chrono::Utc::now());
    let bytes = bundle.to_kv_vec().expect("encode");
    bundles
        .put("bundle", bytes::Bytes::from(bytes))
        .await
        .expect("publish");

    let handle = Box::pin(ConfigHandle::connect_buckets(&client, &name, &city))
        .await
        .expect("watch");
    assert_eq!(handle.version(), 1);

    bundles
        .put("bundle", bytes::Bytes::from_static(b"not-json"))
        .await
        .expect("bad publish");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(handle.version(), 1, "invalid bundle stays off the handle");

    let _ = jetstream.delete_key_value(&name).await;
    let _ = jetstream.delete_key_value(&city).await;
}
