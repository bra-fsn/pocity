//! In-memory checks for the business and avatar routes.
//!
//! `AppState::for_tests` opens a pool so the clock and config exist. The
//! handlers never query it: [`super::store::run_mem`] supplies the rows.

use std::collections::BTreeMap;

use chrono::TimeDelta;
use terra_core::domain::{AccountId, CityId, CivicKind, Housing, PlotKind, TravelMode};
use uuid::Uuid;

use super::econ::Econ;
use super::host;
use super::logic::business_name;
use super::model::{
    FireRequest, HireRequest, NudgeRequest, OpenRequest, PatchBusinessRequest, TrainingRequest,
    TravelRequest,
};
use super::store::run_mem;
use super::world::World;
use crate::avatar::{self};
use crate::business::{self};
use crate::error::ApiError;
use crate::state::{AppState, MailCapture};

fn parts(adj: &str, noun: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        (String::from("adj"), adj.to_owned()),
        (String::from("noun"), noun.to_owned()),
    ])
}

fn open_body(plot: &str) -> OpenRequest {
    OpenRequest {
        plot_id: plot.to_owned(),
        category: String::from("cafe"),
        name_parts: parts("sunny", "bear"),
    }
}

fn state() -> AppState {
    let url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| String::from("postgres://127.0.0.1/terra"));
    AppState::for_tests(&url, MailCapture::default())
        .expect("postgres so the test clock and config can be built")
}

fn cafe_world() -> (World, AccountId, AccountId) {
    let mut world = World::new();
    let budapest = CityId::new(1_244_004);
    let pilis = CityId::new(999_001);
    world.city(
        budapest,
        "Budapest",
        "Europe/Budapest",
        19.040_235,
        47.497_912,
    );
    world.city(
        pilis,
        "Pilisvörösvár",
        "Europe/Budapest",
        18.910_6,
        47.614_2,
    );
    let owner = world.spawn(
        "en",
        Housing::Owner,
        "barista",
        10_000_000,
        budapest,
        19.041,
        47.498,
    );
    let other = world.spawn(
        "en",
        Housing::Owner,
        "barista",
        10_000_000,
        budapest,
        19.041,
        47.498,
    );
    let plot = world.plot(
        owner,
        "w100",
        budapest,
        PlotKind::Commercial,
        400.0,
        19.041,
        47.498,
        false,
    );
    let poi = world.poi(
        "n100",
        Some(&plot),
        "Old Cafe",
        Some("cafe"),
        None,
        19.041,
        47.498,
        budapest,
    );
    world.poi(
        "n101",
        None,
        "Corner",
        Some("cafe"),
        None,
        19.042,
        47.498,
        budapest,
    );
    world.poi(
        "n900",
        None,
        "University",
        None,
        Some(CivicKind::University),
        19.043,
        47.499,
        budapest,
    );
    world.poi(
        "n901",
        None,
        "Far",
        Some("cafe"),
        None,
        19.4,
        47.8,
        budapest,
    );
    world.poi(
        "n902",
        None,
        "Other city",
        Some("cafe"),
        None,
        18.910_6,
        47.614_2,
        pilis,
    );
    world.settle(owner, &plot, &poi);
    (world, owner, other)
}

#[allow(clippy::too_many_lines)] // one scenario per test
#[tokio::test]
async fn sunny_bear_cafe_books_travel_and_school() {
    let state = state();
    let (world, owner, other) = cafe_world();
    let idem = Uuid::now_v7();
    let (opened, world) = run_mem(world, async {
        business::open_business(&state, owner, idem, open_body("w100")).await
    })
    .await;
    let opened = opened.expect("open");
    let json = serde_json::to_value(&opened).expect("json");
    assert_eq!(json["name_parts"]["adj"], "sunny");
    assert_eq!(json["name_parts"]["noun"], "bear");
    assert_eq!(json["category"], "cafe");
    assert_eq!(json["status"], "open");
    assert_eq!(json["today"]["customers"], 0);
    assert_eq!(json["today"]["revenue"], 0);
    assert_eq!(json["series_30d"], serde_json::json!([]));
    assert_eq!(json["hint_key"], "biz.hint.full_add_staff");
    assert!(json["quality"].as_f64().is_some());
    let compiled = host::bundle(&state);
    let econ = Econ::new(&compiled);
    let biz = world.business(opened.business_id).expect("row");
    assert_eq!(business_name(&econ, "en", &biz), "Sunny Bear Café");
    assert_eq!(biz.origin_poi_id.expect("takeover").as_str(), "n100");

    let (hidden, world) = run_mem(world, async {
        business::get_business(&state, other, opened.business_id).await
    })
    .await;
    let hidden = serde_json::to_value(hidden.expect("get")).expect("json");
    assert!(hidden.get("today").is_none());

    let (patched, world) = run_mem(world, async {
        business::patch_business(
            &state,
            owner,
            opened.business_id,
            Uuid::now_v7(),
            PatchBusinessRequest {
                price_level: Some(String::from("premium")),
                hours: Some(String::from("evening")),
                staff: None,
            },
        )
        .await
    })
    .await;
    let patched = patched.expect("patch");
    assert!(patched.effective_from.is_some());
    assert_eq!(patched.price_level.as_str(), "premium");

    let (over, world) = run_mem(world, async {
        business::patch_business(
            &state,
            owner,
            opened.business_id,
            Uuid::now_v7(),
            PatchBusinessRequest {
                price_level: None,
                hours: None,
                staff: Some(2),
            },
        )
        .await
    })
    .await;
    match over.expect_err("staff cap") {
        ApiError::Validation { field } => assert_eq!(field, "staff"),
        other => panic!("unexpected {}", other.code()),
    }

    let (first, world) = run_mem(world, async { avatar::choices(&state, owner).await }).await;
    let first = serde_json::to_value(first.expect("choices")).expect("json");
    let (second, world) = run_mem(world, async { avatar::choices(&state, owner).await }).await;
    let second = serde_json::to_value(second.expect("choices")).expect("json");
    assert_eq!(first, second);
    let option = first[0]["options"][0]["id"].as_str().expect("option");
    assert!(first[0]["options"][0].get("familiarity").is_some());
    assert!(first[0]["options"][0].get("lon").is_some());
    assert!(first[0]["options"][0].get("lat").is_some());
    let (chosen, world) = run_mem(world, async {
        avatar::choose(&state, owner, Uuid::now_v7(), "morning", option).await
    })
    .await;
    chosen.expect("choose");
    let (again, world) = run_mem(world, async {
        avatar::choose(&state, owner, Uuid::now_v7(), "morning", option).await
    })
    .await;
    assert_eq!(again.expect_err("twice").code(), "conflict");
    let (avatar_json, world) =
        run_mem(world, async { avatar::get_avatar(&state, owner).await }).await;
    let avatar_json = avatar_json.expect("avatar");
    let social = avatar_json["traits"]["social"].as_f64().expect("trait");
    assert!((social - 0.05).abs() < 0.001, "{social}");

    let (quotes, world) = run_mem(world, async {
        avatar::travel_quote(
            &state,
            owner,
            TravelRequest {
                to_city_id: 999_001,
                mode: None,
                max_fare: None,
            },
        )
        .await
    })
    .await;
    let quotes = quotes.expect("quote");
    assert!(quotes.iter().any(|item| item.mode == TravelMode::Train));
    assert!(quotes.iter().all(|item| item.mode != TravelMode::Flight));
    let train = quotes
        .iter()
        .find(|item| item.mode == TravelMode::Train)
        .expect("train");
    let fare = train.fare;
    let duration = train.duration_s;
    let before = world.balance_of(owner).expect("balance");
    let (booked, world) = run_mem(world, async {
        avatar::travel(
            &state,
            owner,
            Uuid::now_v7(),
            TravelRequest {
                to_city_id: 999_001,
                mode: Some(String::from("train")),
                max_fare: None,
            },
        )
        .await
    })
    .await;
    let booked = booked.expect("travel");
    let depart = booked["travel"]["depart"].as_str().expect("depart");
    let arrive = booked["travel"]["arrive"].as_str().expect("arrive");
    let depart = chrono::DateTime::parse_from_rfc3339(depart).expect("depart");
    let arrive = chrono::DateTime::parse_from_rfc3339(arrive).expect("arrive");
    let elapsed = (arrive - depart).num_seconds();
    assert!((elapsed - duration).abs() <= 2, "{elapsed} vs {duration}");
    assert_eq!(before - world.balance_of(owner).expect("balance"), fare);
    let unsped = rules_unsped(&state, 19.041, 47.498, 18.910_6, 47.614_2);
    assert!(
        (duration * 24 - unsped).abs() <= 24,
        "{duration} vs {unsped}"
    );

    let before = world.balance_of(owner).expect("balance");
    let (trained, world) = run_mem(world, async {
        avatar::train(
            &state,
            owner,
            Uuid::now_v7(),
            TrainingRequest {
                profession: String::from("nurse"),
            },
        )
        .await
    })
    .await;
    let trained = trained.expect("train");
    assert_eq!(trained["training"]["profession"], "nurse");
    assert_eq!(trained["training"]["school_poi"], "n900");
    assert!(trained["training"].get("fee_paid").is_none());
    let until =
        chrono::DateTime::parse_from_rfc3339(trained["training"]["until"].as_str().expect("until"))
            .expect("until");
    let expected = state.now() + TimeDelta::days(14);
    assert!(
        (until.signed_duration_since(expected).num_seconds()).abs() < 10,
        "{until}"
    );
    assert_eq!(
        before - world.balance_of(owner).expect("balance"),
        14 * 8 * 100
    );
    let _ = world;
}

#[tokio::test]
async fn trip_redirects_midway_and_arrives_at_its_own_time() {
    let state = state();
    let (world, owner, _other) = cafe_world();
    let book = |to: i64| TravelRequest {
        to_city_id: to,
        mode: Some(String::from("train")),
        max_fare: None,
    };
    let (first, mut world) = run_mem(world, async {
        avatar::travel(&state, owner, Uuid::now_v7(), book(999_001)).await
    })
    .await;
    let first = first.expect("travel");
    let start_lon = first["lon"].as_f64().expect("lon");
    let duration = (chrono::DateTime::parse_from_rfc3339(first["travel"]["arrive"].as_str().expect("a"))
        .expect("arrive")
        - chrono::DateTime::parse_from_rfc3339(first["travel"]["depart"].as_str().expect("d"))
            .expect("depart"))
    .num_seconds();
    assert!(duration >= 4, "{duration}");

    // Half way: still travelling, then redirected back from the half-way point.
    world.age_travel(owner, duration / 2);
    let paid_before = world.balance_of(owner).expect("balance");
    let (second, mut world) = run_mem(world, async {
        avatar::travel(&state, owner, Uuid::now_v7(), book(1_244_004)).await
    })
    .await;
    let second = second.expect("redirect is allowed");
    let from = second["travel"]["from"][0].as_f64().expect("from lon");
    assert!(
        (from - start_lon).abs() > 0.01 && (from - 18.910_6).abs() > 0.01,
        "left from {from}, not an end point"
    );
    assert_eq!(second["travel"]["to_city"], 1_244_004);
    assert!(world.balance_of(owner).expect("balance") < paid_before);

    // Past its own arrival time the next read settles it, without a tick.
    world.age_travel(owner, 3_600);
    let (done, world) = run_mem(world, async { avatar::get_avatar(&state, owner).await }).await;
    let done = done.expect("avatar");
    assert!(done["travel"].is_null(), "{done}");
    assert_eq!(done["city_id"], 1_244_004);
    assert!((done["lon"].as_f64().expect("lon") - 19.040_235).abs() < 0.01);
    let notes = world.notes_for(owner);
    assert!(notes.iter().any(|note| note.kind == "arrived"));
}

fn book(to: i64, mode: &str, max_fare: Option<i64>) -> TravelRequest {
    TravelRequest {
        to_city_id: to,
        mode: Some(String::from(mode)),
        max_fare,
    }
}

#[tokio::test]
async fn booking_is_refused_above_the_quoted_fare_and_for_an_unoffered_mode() {
    let state = state();
    let (world, owner, _other) = cafe_world();
    let (quotes, world) = run_mem(world, async {
        avatar::travel_quote(
            &state,
            owner,
            TravelRequest {
                to_city_id: 999_001,
                mode: None,
                max_fare: None,
            },
        )
        .await
    })
    .await;
    let fare = quotes
        .expect("quote")
        .iter()
        .find(|item| item.mode == TravelMode::Train)
        .expect("train")
        .fare;
    let before = world.balance_of(owner).expect("balance");
    let (low, world) = run_mem(world, async {
        avatar::travel(&state, owner, Uuid::now_v7(), book(999_001, "train", Some(fare - 1))).await
    })
    .await;
    assert_eq!(low.expect_err("too dear").code(), "price_changed");
    assert_eq!(world.balance_of(owner).expect("balance"), before);
    let (flight, world) = run_mem(world, async {
        avatar::travel(&state, owner, Uuid::now_v7(), book(999_001, "flight", None)).await
    })
    .await;
    assert_eq!(flight.expect_err("no flight").code(), "mode_unavailable");
    let (ok, world) = run_mem(world, async {
        avatar::travel(&state, owner, Uuid::now_v7(), book(999_001, "train", Some(fare))).await
    })
    .await;
    ok.expect("the quoted fare is accepted");
    assert_eq!(before - world.balance_of(owner).expect("balance"), fare);
}

#[tokio::test]
async fn a_retried_booking_changes_nothing_even_when_it_is_free() {
    let state = state();
    let (world, owner, _other) = cafe_world();
    let key = Uuid::now_v7();
    let (first, world) = run_mem(world, async {
        avatar::travel(&state, owner, key, book(999_001, "walk", None)).await
    })
    .await;
    let first = first.expect("walk");
    let (again, _world) = run_mem(world, async {
        avatar::travel(&state, owner, key, book(999_001, "walk", None)).await
    })
    .await;
    assert_eq!(again.expect("replay")["travel"], first["travel"]);

    // Paid, and retried after the arrival time: still one booking, one notice.
    let (world2, owner2, _) = cafe_world();
    let key = Uuid::now_v7();
    let (_, mut world2) = run_mem(world2, async {
        avatar::travel(&state, owner2, key, book(999_001, "train", None)).await
    })
    .await;
    let paid = world2.balance_of(owner2).expect("balance");
    world2.age_travel(owner2, 3_600);
    let (replay, world2) = run_mem(world2, async {
        avatar::travel(&state, owner2, key, book(999_001, "train", None)).await
    })
    .await;
    let replay = replay.expect("replay");
    assert_eq!(world2.balance_of(owner2).expect("balance"), paid);
    assert!(replay["travel"].is_null(), "settled once: {replay}");
    let notes = world2.notes_for(owner2);
    assert_eq!(notes.iter().filter(|n| n.kind == "arrived").count(), 1);
}

#[tokio::test]
async fn settling_twice_notifies_and_writes_the_diary_once() {
    let state = state();
    let (world, owner, _other) = cafe_world();
    let (_, mut world) = run_mem(world, async {
        avatar::travel(&state, owner, Uuid::now_v7(), book(999_001, "train", None)).await
    })
    .await;
    world.age_travel(owner, 3_600);
    let (_, world) = run_mem(world, async { avatar::get_avatar(&state, owner).await }).await;
    let (_, world) = run_mem(world, async { avatar::get_avatar(&state, owner).await }).await;
    let notes = world.notes_for(owner);
    assert_eq!(notes.iter().filter(|n| n.kind == "arrived").count(), 1);
    let (days, _) = run_mem(world, async { avatar::diary(&state, owner, Some(7)).await }).await;
    let facts: Vec<_> = days
        .expect("diary")
        .into_iter()
        .flat_map(|day| day.facts)
        .filter(|fact| fact["k"] == "arrived")
        .collect();
    assert_eq!(facts.len(), 1, "{facts:?}");
    assert_eq!(facts[0]["city_id"], 999_001);
}

#[tokio::test]
async fn actions_settle_an_arrived_trip_first() {
    let state = state();
    let (world, owner, _other) = cafe_world();
    let (_, mut world) = run_mem(world, async {
        avatar::travel(&state, owner, Uuid::now_v7(), book(999_001, "train", None)).await
    })
    .await;
    world.age_travel(owner, 3_600);
    let (patched, world) = run_mem(world, async {
        avatar::patch_avatar(
            &state,
            owner,
            Uuid::now_v7(),
            crate::business::model::PatchAvatarRequest {
                hobbies: None,
                daily_budget: Some(500),
            },
        )
        .await
    })
    .await;
    let patched = patched.expect("patch");
    assert!(patched["travel"].is_null(), "{patched}");
    assert_eq!(patched["city_id"], 999_001);
    assert_eq!(world.notes_for(owner).iter().filter(|n| n.kind == "arrived").count(), 1);
}

fn rules_unsped(state: &AppState, lon: f64, lat: f64, to_lon: f64, to_lat: f64) -> i64 {
    let compiled = host::bundle(state);
    let kmh = compiled.bundle().travel.modes.train.kmh;
    let metres = super::rules::distance_m((lon, lat), (to_lon, to_lat));
    let seconds = (metres / 1000.0 / kmh * 3600.0).round();
    if !seconds.is_finite() || seconds < 0.0 {
        return 0;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        seconds as i64
    }
}

#[allow(clippy::too_many_lines)] // one scenario per test
#[tokio::test]
async fn restrictions_and_hiring() {
    let state = state();
    let budapest = CityId::new(1_244_004);

    let mut world = World::new();
    world.city(budapest, "Budapest", "Europe/Budapest", 19.04, 47.49);
    let homeless = world.spawn(
        "en",
        Housing::Homeless,
        "barista",
        1_000,
        budapest,
        19.04,
        47.49,
    );
    world.plot(
        homeless,
        "w1",
        budapest,
        PlotKind::Commercial,
        400.0,
        19.04,
        47.49,
        false,
    );
    let (err, _) = run_mem(world, async {
        business::open_business(&state, homeless, Uuid::now_v7(), open_body("w1")).await
    })
    .await;
    assert_eq!(err.expect_err("homeless").code(), "homeless_restriction");

    let mut world = World::new();
    world.city(budapest, "Budapest", "Europe/Budapest", 19.04, 47.49);
    let owner = world.spawn(
        "en",
        Housing::Owner,
        "barista",
        1_000,
        budapest,
        19.04,
        47.49,
    );
    world.plot(
        owner,
        "w2",
        budapest,
        PlotKind::Commercial,
        400.0,
        19.04,
        47.49,
        true,
    );
    let (err, _) = run_mem(world, async {
        business::open_business(&state, owner, Uuid::now_v7(), open_body("w2")).await
    })
    .await;
    assert_eq!(err.expect_err("frozen").code(), "plot_frozen");

    let mut world = World::new();
    world.city(budapest, "Budapest", "Europe/Budapest", 19.04, 47.49);
    let owner = world.spawn(
        "en",
        Housing::Owner,
        "barista",
        1_000,
        budapest,
        19.04,
        47.49,
    );
    world.plot(
        owner,
        "w3",
        budapest,
        PlotKind::Residential,
        400.0,
        19.04,
        47.49,
        false,
    );
    let (err, _) = run_mem(world, async {
        business::open_business(&state, owner, Uuid::now_v7(), open_body("w3")).await
    })
    .await;
    assert_eq!(err.expect_err("residential").code(), "zoning");

    let mut world = World::new();
    world.city(budapest, "Budapest", "Europe/Budapest", 19.04, 47.49);
    let owner = world.spawn(
        "en",
        Housing::Owner,
        "barista",
        1_000,
        budapest,
        19.04,
        47.49,
    );
    let plot = world.plot(
        owner,
        "w4",
        budapest,
        PlotKind::Commercial,
        400.0,
        19.04,
        47.49,
        false,
    );
    world.make_civic(&plot, CivicKind::Library);
    let (err, _) = run_mem(world, async {
        business::open_business(&state, owner, Uuid::now_v7(), open_body("w4")).await
    })
    .await;
    assert_eq!(err.expect_err("civic").code(), "public_building");

    let mut world = World::new();
    world.city(budapest, "Budapest", "Europe/Budapest", 19.04, 47.49);
    let owner = world.spawn(
        "en",
        Housing::Owner,
        "barista",
        5_000_000,
        budapest,
        19.04,
        47.49,
    );
    let worker = world.spawn(
        "en",
        Housing::Renter,
        "barista",
        1_000,
        budapest,
        19.041,
        47.491,
    );
    let plot = world.plot(
        owner,
        "w5",
        budapest,
        PlotKind::Commercial,
        8_000.0,
        19.04,
        47.49,
        false,
    );
    world.poi(
        "n5",
        Some(&plot),
        "Cafe",
        Some("cafe"),
        None,
        19.04,
        47.49,
        budapest,
    );
    let (opened, world) = run_mem(world, async {
        business::open_business(&state, owner, Uuid::now_v7(), open_body("w5")).await
    })
    .await;
    let opened = opened.expect("large cafe");
    let (patched, world) = run_mem(world, async {
        business::patch_business(
            &state,
            owner,
            opened.business_id,
            Uuid::now_v7(),
            PatchBusinessRequest {
                price_level: None,
                hours: None,
                staff: Some(2),
            },
        )
        .await
    })
    .await;
    patched.expect("staff 2");
    let hire = HireRequest {
        account_id: worker,
        wage_per_hour: 710,
    };
    let (hired, mut world) = run_mem(world, async {
        business::hire(&state, owner, opened.business_id, Uuid::now_v7(), hire).await
    })
    .await;
    hired.expect("hire");
    let notes = world.notes_for(worker);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].kind, "hired");
    assert_eq!(notes[0].payload["wage_per_hour"], 710);
    let employed = world.avatar_snap(worker).expect("worker");
    assert_eq!(employed.workplace_business_id, Some(opened.business_id));
    let second = world.spawn(
        "en",
        Housing::Renter,
        "barista",
        1_000,
        budapest,
        19.041,
        47.491,
    );
    let (seated, mut world) = run_mem(world, async {
        business::hire(
            &state,
            owner,
            opened.business_id,
            Uuid::now_v7(),
            HireRequest {
                account_id: second,
                wage_per_hour: 710,
            },
        )
        .await
    })
    .await;
    seated.expect("second hire fits the staff of two");
    let third = world.spawn(
        "en",
        Housing::Renter,
        "barista",
        1_000,
        budapest,
        19.041,
        47.492,
    );
    let (err, world) = run_mem(world, async {
        business::hire(
            &state,
            owner,
            opened.business_id,
            Uuid::now_v7(),
            HireRequest {
                account_id: third,
                wage_per_hour: 710,
            },
        )
        .await
    })
    .await;
    match err.expect_err("over staff") {
        ApiError::Validation { field } => assert_eq!(field, "staff"),
        other => panic!("unexpected {}", other.code()),
    }
    let (err, world) = run_mem(world, async {
        business::patch_business(
            &state,
            owner,
            opened.business_id,
            Uuid::now_v7(),
            PatchBusinessRequest {
                price_level: None,
                hours: None,
                staff: Some(1),
            },
        )
        .await
    })
    .await;
    match err.expect_err("below hired") {
        ApiError::Validation { field } => assert_eq!(field, "staff"),
        other => panic!("unexpected {}", other.code()),
    }
    let (fired, world) = run_mem(world, async {
        business::fire(
            &state,
            owner,
            opened.business_id,
            Uuid::now_v7(),
            FireRequest { account_id: worker },
        )
        .await
    })
    .await;
    fired.expect("fire");
    let notes = world.notes_for(worker);
    assert!(notes.iter().any(|note| note.kind == "fired"));
    let employed = world.avatar_snap(worker).expect("worker");
    assert!(employed.workplace_business_id.is_none());
    assert!(employed.wage_override.is_none());
    assert!(employed.workplace_poi_id.is_some());
    let _ = world;
}

#[allow(clippy::too_many_lines)] // one scenario per test
#[tokio::test]
async fn nudge_limit_and_quit() {
    let state = state();
    let (world, owner, worker) = cafe_world();
    let mut world = world;
    let plot = world.plot(
        owner,
        "w800",
        CityId::new(1_244_004),
        PlotKind::Commercial,
        8_000.0,
        19.041,
        47.498,
        false,
    );
    world.poi(
        "n800",
        Some(&plot),
        "Big",
        Some("cafe"),
        None,
        19.041,
        47.498,
        CityId::new(1_244_004),
    );
    let (opened, world) = run_mem(world, async {
        business::open_business(&state, owner, Uuid::now_v7(), open_body("w800")).await
    })
    .await;
    let opened = opened.expect("open");
    let (ready, world) = run_mem(world, async {
        business::patch_business(
            &state,
            owner,
            opened.business_id,
            Uuid::now_v7(),
            PatchBusinessRequest {
                price_level: None,
                hours: None,
                staff: Some(1),
            },
        )
        .await
    })
    .await;
    ready.expect("staff");
    let (hired, world) = run_mem(world, async {
        business::hire(
            &state,
            owner,
            opened.business_id,
            Uuid::now_v7(),
            HireRequest {
                account_id: worker,
                wage_per_hour: 800,
            },
        )
        .await
    })
    .await;
    hired.expect("hire");
    let (left, world) = run_mem(world, async {
        avatar::quit(&state, worker, Uuid::now_v7()).await
    })
    .await;
    left.expect("quit");
    let worker_row = world.avatar_snap(worker).expect("worker");
    assert!(worker_row.workplace_business_id.is_none());
    assert!(worker_row.workplace_poi_id.is_some());
    assert!(
        !world
            .notes_for(worker)
            .iter()
            .any(|note| note.kind == "fired")
    );

    let (far, world) = run_mem(world, async {
        avatar::nudge(
            &state,
            owner,
            Uuid::now_v7(),
            NudgeRequest {
                place_id: String::from("n901"),
            },
        )
        .await
    })
    .await;
    match far.expect_err("far") {
        ApiError::Validation { field } => assert_eq!(field, "place_id"),
        other => panic!("unexpected {}", other.code()),
    }
    let (away, world) = run_mem(world, async {
        avatar::nudge(
            &state,
            owner,
            Uuid::now_v7(),
            NudgeRequest {
                place_id: String::from("n902"),
            },
        )
        .await
    })
    .await;
    assert_eq!(away.expect_err("city").code(), "not_in_city");

    let (nudged, world) = run_mem(world, async {
        avatar::nudge(
            &state,
            owner,
            Uuid::now_v7(),
            NudgeRequest {
                place_id: String::from("n100"),
            },
        )
        .await
    })
    .await;
    let nudged = nudged.expect("nudge");
    assert_eq!(nudged["activity"]["place_id"], "n100");
    assert_eq!(nudged["activity"]["kind"], "nudge");
    let mut world = world;
    for _ in 0..2 {
        let (step, next) = run_mem(world, async {
            avatar::nudge(
                &state,
                owner,
                Uuid::now_v7(),
                NudgeRequest {
                    place_id: String::from("n101"),
                },
            )
            .await
        })
        .await;
        step.expect("nudge");
        world = next;
    }
    let (blocked, _world) = run_mem(world, async {
        avatar::nudge(
            &state,
            owner,
            Uuid::now_v7(),
            NudgeRequest {
                place_id: String::from("n101"),
            },
        )
        .await
    })
    .await;
    assert_eq!(blocked.expect_err("limit").code(), "cooldown");
}

#[test]
fn routers_mount() {
    let _ = crate::routes::business::router();
    let _ = crate::routes::avatar::router();
}

#[tokio::test]
async fn hire_stops_at_the_floor_area_cap_even_when_staff_was_set_higher() {
    let state = state();
    let budapest = CityId::new(1_244_004);
    let mut world = World::new();
    world.city(budapest, "Budapest", "Europe/Budapest", 19.04, 47.49);
    let owner = world.spawn(
        "en",
        Housing::Owner,
        "barista",
        5_000_000,
        budapest,
        19.04,
        47.49,
    );
    let first = world.spawn(
        "en",
        Housing::Renter,
        "barista",
        1_000,
        budapest,
        19.041,
        47.491,
    );
    let second = world.spawn(
        "en",
        Housing::Renter,
        "barista",
        1_000,
        budapest,
        19.041,
        47.492,
    );
    let plot = world.plot(
        owner,
        "w6",
        budapest,
        PlotKind::Commercial,
        60.0,
        19.04,
        47.49,
        false,
    );
    world.poi(
        "n6",
        Some(&plot),
        "Cafe",
        Some("cafe"),
        None,
        19.04,
        47.49,
        budapest,
    );
    let (opened, mut world) = run_mem(world, async {
        business::open_business(&state, owner, Uuid::now_v7(), open_body("w6")).await
    })
    .await;
    let opened = opened.expect("small cafe");
    // An older, larger staff setting (the area may have been bigger, or the
    // cap lower) must not let hiring run past what the floor area allows.
    let mut biz = world.business(opened.business_id).expect("business");
    biz.staff = 9;
    world.save_business(&biz);
    let cap = {
        let compiled = host::bundle(&state);
        Econ::new(&compiled).staff_cap(60.0, biz.category)
    };
    let mut hired = 0;
    for worker in [first, second] {
        let (result, next) = run_mem(world, async {
            business::hire(
                &state,
                owner,
                opened.business_id,
                Uuid::now_v7(),
                HireRequest {
                    account_id: worker,
                    wage_per_hour: 710,
                },
            )
            .await
        })
        .await;
        world = next;
        match result {
            Ok(()) => hired += 1,
            Err(ApiError::Validation { field }) => assert_eq!(field, "staff"),
            Err(other) => panic!("unexpected {}", other.code()),
        }
    }
    assert_eq!(hired, cap.min(2), "cap {cap}");
    assert!(hired <= cap);
}

#[tokio::test]
async fn a_business_cannot_be_managed_once_the_plot_has_another_owner() {
    let state = state();
    let budapest = CityId::new(1_244_004);
    let mut world = World::new();
    world.city(budapest, "Budapest", "Europe/Budapest", 19.04, 47.49);
    let seller = world.spawn(
        "en",
        Housing::Owner,
        "barista",
        5_000_000,
        budapest,
        19.04,
        47.49,
    );
    let buyer = world.spawn(
        "en",
        Housing::Owner,
        "barista",
        5_000_000,
        budapest,
        19.04,
        47.49,
    );
    let plot = world.plot(
        seller,
        "w7",
        budapest,
        PlotKind::Commercial,
        400.0,
        19.04,
        47.49,
        false,
    );
    world.poi(
        "n7",
        Some(&plot),
        "Cafe",
        Some("cafe"),
        None,
        19.04,
        47.49,
        budapest,
    );
    let (opened, mut world) = run_mem(world, async {
        business::open_business(&state, seller, Uuid::now_v7(), open_body("w7")).await
    })
    .await;
    let opened = opened.expect("cafe");
    // The plot is sold from under the business; the business row stays.
    world.set_plot_owner(&plot, buyer);
    let (err, _) = run_mem(world, async {
        business::patch_business(
            &state,
            seller,
            opened.business_id,
            Uuid::now_v7(),
            PatchBusinessRequest {
                price_level: None,
                hours: None,
                staff: Some(1),
            },
        )
        .await
    })
    .await;
    assert_eq!(err.expect_err("old owner").code(), "not_owner");
}
