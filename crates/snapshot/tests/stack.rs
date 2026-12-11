//! Publishes a tick and a city event into the local stack and checks the objects.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::Row;
use terra_snapshot::Service;
use terra_snapshot::model::{self, CityFile, PlotLayerStatus, TileFile};
use terra_snapshot::tiles;

#[tokio::test]
#[ignore = "needs the compose stack (Postgres, NATS, S3)"]
async fn publishes_tick_and_city_event() {
    let mut service = Box::pin(Service::from_env()).await.expect("connect");
    let _ = service.replay_events().await;
    service.subscribe().await.expect("subscribe");

    let pool = service.pool().clone();
    let building = sqlx::query(
        "select b.plot_id, b.city_id
         from registry.buildings b
         left join game.holdings h on h.plot_id = b.plot_id
         where h.plot_id is null
           and b.city_id is not null
           and b.geom is not null
           and not exists (
               select 1 from game.rentals r
               where r.plot_id = b.plot_id and r.status <> 'ended'
           )
         limit 1",
    )
    .fetch_optional(&pool)
    .await
    .expect("pick building")
    .expect("registry has no free building");
    let plot_id: String = building.try_get("plot_id").expect("plot");
    let city_id: i64 = building.try_get("city_id").expect("city");
    let had_state: bool =
        sqlx::query_scalar("select exists(select 1 from game.city_state where city_id = $1)")
            .bind(city_id)
            .fetch_one(&pool)
            .await
            .expect("state");
    let had_active: bool =
        sqlx::query_scalar("select exists(select 1 from game.active_cities where city_id = $1)")
            .bind(city_id)
            .fetch_one(&pool)
            .await
            .expect("active");

    let account = uuid::Uuid::parse_str("00000000-0000-7000-8000-000000000018").expect("account");
    let rental = uuid::Uuid::parse_str("00000000-0000-7000-8000-000000000118").expect("rental");
    let cleanup = async {
        let _ = sqlx::query("delete from game.rentals where rental_id = $1")
            .bind(rental)
            .execute(&pool)
            .await;
        let _ = sqlx::query("delete from game.holdings where plot_id = $1 and owner = $2")
            .bind(&plot_id)
            .bind(account)
            .execute(&pool)
            .await;
        let _ = sqlx::query("delete from game.accounts where account_id = $1")
            .bind(account)
            .execute(&pool)
            .await;
        if !had_state {
            let _ = sqlx::query("delete from game.city_state where city_id = $1")
                .bind(city_id)
                .execute(&pool)
                .await;
        }
        if !had_active {
            let _ = sqlx::query("delete from game.active_cities where city_id = $1")
                .bind(city_id)
                .execute(&pool)
                .await;
        }
    };

    let seeded = seed(
        &pool, &plot_id, city_id, account, rental, had_state, had_active,
    )
    .await;
    if let Err(err) = seeded {
        cleanup.await;
        panic!("seed failed: {err}");
    }

    let hour = DateTime::parse_from_rfc3339("2026-12-10T21:00:00Z")
        .expect("hour")
        .with_timezone(&Utc);
    let client = async_nats::connect(std::env::var("NATS_URL").expect("NATS_URL"))
        .await
        .expect("nats");
    let js = async_nats::jetstream::new(client);
    publish(
        &js,
        "world.tick.done",
        &json!({
            "city_id": city_id,
            "hour": hour,
            "duration_ms": 12,
            "metrics": {"members": 1, "avatars_present": 1},
            "ts": hour,
        }),
    )
    .await;
    publish(
        &js,
        &format!("city.{city_id}.event"),
        &json!({
            "kind": "tenant_found",
            "plot_id": plot_id,
            "data": {},
            "ts": hour,
        }),
    )
    .await;
    publish(
        &js,
        "world.tick.hour_done",
        &json!({"hour": hour, "cities": 1, "failed": 0, "ts": hour}),
    )
    .await;

    let mut saw_hour = false;
    for _ in 0..30 {
        service.poll_batch().await.expect("poll");
        if service_flush_ready(&service) {
            saw_hour = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let report = service.flush().await.expect("flush");
    assert!(saw_hour, "hour_done was not delivered");
    assert!(report.cities >= 1, "city was not exported");

    let point = sqlx::query(
        "select ST_X(centroid)::float8 as lon, ST_Y(centroid)::float8 as lat
         from registry.buildings where plot_id = $1",
    )
    .bind(&plot_id)
    .fetch_one(&pool)
    .await
    .expect("centroid");
    let lon: f64 = point.try_get("lon").expect("lon");
    let lat: f64 = point.try_get("lat").expect("lat");
    let tile = tiles::tile_of(lon, lat).expect("tile");
    let key = model::tile_key(tile.x, tile.y);
    let headers = service.object_headers(&key).await.expect("headers");
    assert_eq!(headers.content_type.as_deref(), Some("application/json"));
    assert_eq!(headers.content_encoding.as_deref(), Some("gzip"));
    assert_eq!(headers.cache_control.as_deref(), Some(model::CACHE_CONTROL));

    let body = service
        .object_json(&key)
        .await
        .expect("tile")
        .expect("tile exists");
    let tile_file: TileFile = serde_json::from_slice(&body).expect("tile json");
    let plot = tile_file.plots.get(&plot_id).expect("plot in tile");
    assert_eq!(plot.s, PlotLayerStatus::Owned);
    assert_eq!(plot.o.as_deref(), Some("Sunny Bear"));
    assert_eq!(plot.r, Some(5_000));
    assert_eq!(plot.v, Some(1));
    assert!(tile_file.rentals.count >= 1);
    assert!(tile_file.rentals.min.is_some_and(|min| min <= 5_000));
    assert!(tile_file.rentals.max.is_some_and(|max| max >= 5_000));

    let city_body = service
        .object_json(&model::city_key(city_id))
        .await
        .expect("city")
        .expect("city exists");
    let city: CityFile = serde_json::from_slice(&city_body).expect("city json");
    assert_eq!(city.city_id, city_id);
    assert!(city.events_24h.iter().any(
        |event| event.kind == "tenant_found" && event.plot.as_deref() == Some(plot_id.as_str())
    ));

    cleanup.await;
    service.flush().await.expect("cleanup flush");
}

fn service_flush_ready(service: &Service) -> bool {
    service.wants_flush()
}

async fn seed(
    pool: &sqlx::PgPool,
    plot_id: &str,
    city_id: i64,
    account: uuid::Uuid,
    rental: uuid::Uuid,
    had_state: bool,
    had_active: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into game.accounts (account_id, email, display_name)
         values ($1, 'snapshot-t18@terrastead.local', 'Sunny Bear')
         on conflict (account_id) do update set display_name = excluded.display_name",
    )
    .bind(account)
    .execute(pool)
    .await?;
    sqlx::query(
        "insert into game.holdings (
            plot_id, owner, status, city_id, geom_frozen, acquired_at, acquired_price
         )
         select $1, $2, 'owned', city_id, geom, now(), 100000
         from registry.buildings where plot_id = $1
         on conflict (plot_id) do nothing",
    )
    .bind(plot_id)
    .bind(account)
    .execute(pool)
    .await?;
    sqlx::query(
        "insert into game.rentals (
            rental_id, plot_id, city_id, landlord, rent_per_day, area_m2, status, unit_no
         ) values ($1, $2, $3, $4, 5000, 60, 'listed', 1)
         on conflict (rental_id) do update set status = 'listed', rent_per_day = 5000",
    )
    .bind(rental)
    .bind(plot_id)
    .bind(city_id)
    .bind(account)
    .execute(pool)
    .await?;
    if !had_state {
        sqlx::query(
            "insert into game.city_state (
                city_id, members, property_tax_rate, sales_tax_rate, inactivity_n, npc_council, vacancy_rate
             ) values ($1, 1, 0.006, 0.08, 5, true, 0.05)
             on conflict (city_id) do nothing",
        )
        .bind(city_id)
        .execute(pool)
        .await?;
    }
    if !had_active {
        sqlx::query(
            "insert into game.active_cities (city_id) values ($1) on conflict (city_id) do nothing",
        )
        .bind(city_id)
        .execute(pool)
        .await?;
    }
    Ok(())
}

async fn publish(js: &async_nats::jetstream::Context, subject: &str, payload: &serde_json::Value) {
    let bytes = serde_json::to_vec(payload).expect("payload");
    js.publish(subject.to_owned(), bytes.into())
        .await
        .expect("publish")
        .await
        .expect("ack publish");
}
