//! Daily diary trim at local 22, and choice notifications.
//!
//! Facts from earlier hours are the rows T15's finalize persisted. This
//! stage replaces that day's rows with three or four facts: weather, mood,
//! and the most interesting visits. `choice_ready` goes to every avatar at
//! the morning and evening slot hours.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use terra_core::cel::Ctx;
use terra_core::domain::{AccountId, DailySlot};

use super::bank::{self, World};
use crate::ctx::{CityCtx, Stage};

/// Diary selection and choice notifications.
pub struct Diary;

/// Pipeline entry for this stage.
pub static STAGE: Diary = Diary;

impl Stage for Diary {
    fn name(&self) -> &'static str {
        "diary"
    }

    fn run<'a>(&'a self, ctx: &'a mut CityCtx) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move { bank::run_stage(self.name(), ctx, apply).await })
    }
}

pub(crate) fn apply(world: &mut World) -> anyhow::Result<()> {
    if !world.begin("diary") {
        return Ok(());
    }
    let morning = world.config.bundle().bond.choices.morning_hour;
    let evening = world.config.bundle().bond.choices.evening_hour;
    if world.local_hour == morning {
        notify_choice(world, DailySlot::Morning);
    }
    if world.local_hour == evening {
        notify_choice(world, DailySlot::Evening);
    }
    if world.local_hour == 22 {
        trim_day(world)?;
    }
    world.flush("diary")
}

fn notify_choice(world: &mut World, slot: DailySlot) {
    let ids: Vec<AccountId> = world.avatars.keys().copied().collect();
    for id in ids {
        world.notify(id, "choice_ready", json!({"slot": slot.as_str()}));
    }
}

fn trim_day(world: &mut World) -> anyhow::Result<()> {
    let pending = std::mem::take(&mut world.diary_buf);
    let mut by_account: BTreeMap<AccountId, Vec<Value>> = BTreeMap::new();
    for ((account, day), facts) in &world.diary_days {
        if *day == world.local_date {
            by_account
                .entry(*account)
                .or_default()
                .extend(facts.clone());
        }
    }
    for fact in pending {
        by_account.entry(fact.account).or_default().push(fact.body);
    }
    let ids: Vec<AccountId> = world.avatars.keys().copied().collect();
    for id in ids {
        let visits = by_account.remove(&id).unwrap_or_default();
        let facts = select_facts(world, id, &visits)?;
        world.diary_days.insert((id, world.local_date), facts);
    }
    Ok(())
}

fn select_facts(world: &World, id: AccountId, visits: &[Value]) -> anyhow::Result<Vec<Value>> {
    let mut ranked: Vec<(i32, String, Value)> = visits
        .iter()
        .filter(|fact| fact.get("k").and_then(Value::as_str) != Some("weather"))
        .filter(|fact| fact.get("k").and_then(Value::as_str) != Some("mood"))
        .map(|fact| {
            let score = interest(fact);
            let key = fact
                .get("place")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            (score, key, fact.clone())
        })
        .filter(|(score, _, _)| *score > 0)
        .collect();
    ranked.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
    ranked.truncate(2);
    let mut facts = vec![weather_fact(world), mood_fact(world, id)?];
    for (_, _, fact) in ranked {
        facts.push(fact);
    }
    if facts.len() < 3 {
        facts.push(json!({"k": "day", "date": world.local_date.to_string()}));
    }
    facts.truncate(4);
    Ok(facts)
}

fn interest(fact: &Value) -> i32 {
    let kind = fact.get("k").and_then(Value::as_str).unwrap_or("");
    let mut score = 0;
    if fact.get("favourite").and_then(Value::as_bool) == Some(true) {
        score += 4;
    }
    if kind == "met" || fact.get("friend").and_then(Value::as_bool) == Some(true) {
        score += 3;
    }
    if fact.get("new").and_then(Value::as_bool) == Some(true) {
        score += 2;
    }
    let price = fact.get("price").and_then(Value::as_i64).unwrap_or(0);
    if price > 0 || kind == "purchase" {
        score += 2;
    }
    if kind == "visit" || kind == "hazard" || kind == "evicted" {
        score += 1;
    }
    score
}

fn weather_fact(world: &World) -> Value {
    json!({
        "k": "weather",
        "cloud": world.weather.cloud,
        "precip": world.weather.precip_mm_h,
        "type": world.weather.precip_type,
        "temp_c": world.weather.temp_c
    })
}

fn mood_fact(world: &World, id: AccountId) -> anyhow::Result<Value> {
    let avatar = world.avatars.get(&id);
    let food = f64::from(avatar.map_or(50.0, |row| row.food));
    let rest = f64::from(avatar.map_or(50.0, |row| row.rest));
    let fun = f64::from(avatar.map_or(50.0, |row| row.fun));
    let mut mood = String::from("content");
    for rule in world.config.mood_rules() {
        let hit = rule.when_expr.eval_bool(&Ctx::new().obj("avatar", |row| {
            row.obj("needs", |needs| {
                needs.num("food", food).num("rest", rest).num("fun", fun)
            })
        }))?;
        if hit {
            rule.mood.as_str().clone_into(&mut mood);
            break;
        }
    }
    Ok(json!({"k": "mood", "mood": mood}))
}

/// Moves this hour's buffer into the day log, except at local 22 where
/// [`apply`] already replaced the day.
#[cfg_attr(not(test), allow(dead_code, reason = "used by tests; wired in later"))]
pub(crate) fn seal_hour(world: &mut World) {
    if world.local_hour == 22 {
        world.diary_buf.clear();
        return;
    }
    let date: NaiveDate = world.local_date;
    for fact in std::mem::take(&mut world.diary_buf) {
        world
            .diary_days
            .entry((fact.account, date))
            .or_default()
            .push(fact.body);
    }
}
