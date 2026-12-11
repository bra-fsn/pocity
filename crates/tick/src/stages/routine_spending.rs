//! Routine visits: meals, hobbies, and shopping.

use std::collections::{HashMap, HashSet};

use chrono::Utc;
use serde_json::json;
use terra_core::cel::CompiledBundle;
use terra_core::domain::{
    AccountId, ActivityKind, BusinessCategory, CivicKind, Coins, LedgerAccount, LedgerKind,
    PriceLevel,
};

use crate::ctx::{AvatarRow, Charged, CityCtx, Place, Stage};
use crate::rules;
use crate::store;
use terra_core::config::NeedPoints;
use terra_core::domain::{Needs, OpeningHours};
use terra_core::economy::business as core_business;
use terra_core::economy::inputs::HourFacts;
use terra_core::economy::routine::{self as core_routine, PlaceOption};

/// The `routine_spending` stage.
pub struct RoutineSpending;

/// Static stage value used by the pipeline.
pub static STAGE: RoutineSpending = RoutineSpending;

impl Stage for RoutineSpending {
    fn name(&self) -> &'static str {
        "routine_spending"
    }

    fn run<'a>(
        &'a self,
        ctx: &'a mut CityCtx,
    ) -> futures::future::BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let mut visits: Vec<(AccountId, String)> = Vec::new();
            let count = ctx.avatars.len();
            for index in 0..count {
                if ctx.avatars[index].skips_life() {
                    continue;
                }
                if let Some(place_id) = spend_one(ctx, index).await? {
                    visits.push((ctx.avatars[index].account_id, place_id));
                }
            }
            record_meetings(ctx, &visits).await?;
            Ok(())
        })
    }
}

async fn spend_one(ctx: &mut CityCtx, index: usize) -> anyhow::Result<Option<String>> {
    let today = ctx.local.date;
    if ctx.avatars[index].spent_day != Some(today) {
        ctx.avatars[index].spent_today = 0;
        ctx.avatars[index].spent_day = Some(today);
        ctx.avatars[index].dirty = true;
    }
    let plan = plan_for(&ctx.avatars[index], ctx);
    let routine_kind = core_activity(ctx);
    let (kind, forced) = match plan {
        Plan::Routine(kind) => (kind, None),
        Plan::Forced { kind, place_id } => (kind, Some(place_id)),
    };
    let until = ctx
        .hour
        .end()
        .ok_or_else(|| anyhow::anyhow!("game hour has no end"))?;
    let chosen = forced
        .as_ref()
        .and_then(|id| find_place(&ctx.places, id).cloned());
    let picked = if let Some(place) = chosen.filter(|place| place_usable(ctx, index, place)) {
        Some(place)
    } else if spends(routine_kind) {
        pick_routine(ctx, index, routine_kind)
    } else {
        None
    };
    let kind = if forced.is_some() && picked.is_some() {
        kind
    } else {
        routine_kind
    };

    if let Some(place) = picked {
        // The wallet cache says it is affordable; the charge asks the database.
        // Either "no" is the same outcome: the purchase is not made.
        let bought = affordable(ctx, index, &place)?
            && pay_and_restore(ctx, index, &place, kind, until).await?;
        if !bought {
            if is_meal(kind) || is_meal(routine_kind) {
                soup(ctx, index, until);
            } else {
                set_step(
                    ctx,
                    index,
                    kind,
                    None,
                    ctx.avatars[index].lon,
                    ctx.avatars[index].lat,
                    until,
                );
            }
            return Ok(None);
        }
        return Ok(Some(place.id));
    }

    if is_meal(kind) {
        soup(ctx, index, until);
        return Ok(None);
    }
    let (lon, lat) = step_position(ctx, index, kind);
    set_step(ctx, index, kind, None, lon, lat, until);
    Ok(None)
}

enum Plan {
    Routine(ActivityKind),
    Forced {
        kind: ActivityKind,
        place_id: String,
    },
}

fn plan_for(avatar: &AvatarRow, ctx: &CityCtx) -> Plan {
    let start = ctx.hour.start();
    if avatar.activity_kind == Some(ActivityKind::Nudge)
        && avatar.activity_until.is_some_and(|until| until > start)
        && let Some(place) = avatar.activity_place.clone()
    {
        return Plan::Forced {
            kind: ActivityKind::Nudge,
            place_id: place,
        };
    }
    let morning = ctx.config.bundle().bond.choices.morning_hour;
    let evening = ctx.config.bundle().bond.choices.evening_hour;
    if ctx.local.hour == morning
        && let Some(place) = ctx
            .choices
            .get(&(avatar.account_id, String::from("morning")))
    {
        return Plan::Forced {
            kind: ActivityKind::Lunch,
            place_id: place.clone(),
        };
    }
    if ctx.local.hour == evening
        && let Some(place) = ctx
            .choices
            .get(&(avatar.account_id, String::from("evening")))
    {
        return Plan::Forced {
            kind: ActivityKind::Hobby,
            place_id: place.clone(),
        };
    }
    Plan::Routine(core_activity(ctx))
}

fn spends(kind: ActivityKind) -> bool {
    matches!(
        kind,
        ActivityKind::Breakfast
            | ActivityKind::Lunch
            | ActivityKind::Dinner
            | ActivityKind::Hobby
            | ActivityKind::Shopping
            | ActivityKind::Nudge
    )
}

fn is_meal(kind: ActivityKind) -> bool {
    matches!(
        kind,
        ActivityKind::Breakfast | ActivityKind::Lunch | ActivityKind::Dinner
    )
}

fn place_usable(ctx: &CityCtx, index: usize, place: &Place) -> bool {
    if place.frozen || ctx.holding_frozen(&place.id) {
        return false;
    }
    let avatar = &ctx.avatars[index];
    let distance = rules::distance_m(avatar.lon, avatar.lat, place.lon, place.lat);
    if distance > ctx.config.bundle().bond.visit_radius_m {
        return false;
    }
    place_open(place, ctx.local.hour, &ctx.config)
}

fn place_open(place: &Place, hour: u8, config: &CompiledBundle) -> bool {
    if let Some(hours) = place.hours {
        return core_business::is_open(hours, hour, &config.bundle().businesses);
    }
    if let Some(category) = place.category {
        return category_open(category, hour, config);
    }
    if place.civic_kind.is_some() {
        return core_business::is_open(OpeningHours::Day, hour, &config.bundle().businesses);
    }
    place.outdoor
}

fn category_open(category: BusinessCategory, hour: u8, config: &CompiledBundle) -> bool {
    let Some(spec) = config.bundle().businesses.categories.get(category.as_str()) else {
        return false;
    };
    spec.hour_profile
        .get(usize::from(hour))
        .is_some_and(|weight| *weight > 0.0)
}

fn core_activity(ctx: &CityCtx) -> ActivityKind {
    let hour = HourFacts {
        local: ctx.local.hour,
        weekday: ctx.local.weekday,
        is_holiday: ctx.local.is_holiday,
    };
    core_routine::activity_on(&hour, &ctx.config.bundle().routine)
}

fn restore(needs: Needs, food: f64, rest: f64, fun: f64) -> Needs {
    terra_core::economy::needs::restore(needs, &NeedPoints { food, rest, fun })
}

/// The place kind the routine weights read: category, civic kind, or `park` / `viewpoint`.
fn place_kind(place: &Place) -> String {
    if let Some(category) = place.category {
        return category.as_str().to_owned();
    }
    if let Some(civic) = place.civic_kind {
        return civic.as_str().to_owned();
    }
    if place.osm_value == "viewpoint" {
        return String::from("viewpoint");
    }
    String::from("park")
}

fn pick_routine(ctx: &CityCtx, index: usize, kind: ActivityKind) -> Option<Place> {
    let want = want_for(&ctx.avatars[index], kind, &ctx.config);
    let avatar = &ctx.avatars[index];
    let mut options = Vec::new();
    let mut places = Vec::new();
    for place in &ctx.places {
        if !matches_want(place, &want) || !place_usable(ctx, index, place) {
            continue;
        }
        let visits = ctx
            .familiarity
            .get(&avatar.account_id)
            .and_then(|rows| rows.get(&place.id))
            .map_or(0, |state| u32::try_from(state.visits).unwrap_or(0));
        options.push(PlaceOption {
            kind: place_kind(place),
            distance_m: rules::distance_m(avatar.lon, avatar.lat, place.lon, place.lat),
            indoor: !place.outdoor,
            visits,
        });
        places.push(place);
    }
    let facts = rules::avatar_facts(
        avatar.account_id,
        avatar.needs,
        avatar.housing,
        avatar.traits.clone(),
        avatar.hobbies.clone(),
    );
    let seed = rules::pick_seed(avatar.account_id.as_uuid(), ctx.local.date, kind.as_str());
    let picked =
        core_routine::pick_place(&options, &facts, &ctx.weather, &seed, &ctx.config).ok()??;
    places.get(picked).map(|place| (*place).clone())
}

struct Want {
    categories: HashSet<BusinessCategory>,
    civics: HashSet<CivicKind>,
    parks: bool,
}

fn want_for(avatar: &AvatarRow, kind: ActivityKind, config: &CompiledBundle) -> Want {
    let mut want = Want {
        categories: HashSet::new(),
        civics: HashSet::new(),
        parks: false,
    };
    if is_meal(kind) {
        for category in BusinessCategory::ALL {
            if config
                .bundle()
                .businesses
                .categories
                .get(category.as_str())
                .is_some_and(|spec| spec.need.food > 0.0)
            {
                want.categories.insert(*category);
            }
        }
        return want;
    }
    let labels: Vec<&str> = if kind == ActivityKind::Shopping {
        config
            .bundle()
            .routine
            .hobby_places
            .shopping
            .iter()
            .map(String::as_str)
            .collect()
    } else if kind == ActivityKind::Hobby {
        if avatar.hobbies.is_empty() {
            vec!["leisure"]
        } else {
            avatar
                .hobbies
                .iter()
                .flat_map(|hobby| config.bundle().routine.hobby_places.get(*hobby))
                .map(String::as_str)
                .collect()
        }
    } else {
        Vec::new()
    };
    for label in labels {
        if let Ok(category) = label.parse::<BusinessCategory>() {
            want.categories.insert(category);
        } else if let Ok(civic) = label.parse::<CivicKind>() {
            want.civics.insert(civic);
        } else if label == "park" {
            want.parks = true;
        }
    }
    want
}

fn matches_want(place: &Place, want: &Want) -> bool {
    if place
        .category
        .is_some_and(|category| want.categories.contains(&category))
    {
        return true;
    }
    if place
        .civic_kind
        .is_some_and(|civic| want.civics.contains(&civic))
    {
        return true;
    }
    want.parks && place.outdoor
}

fn affordable(ctx: &CityCtx, index: usize, place: &Place) -> anyhow::Result<bool> {
    let Some(price) = quote(ctx, index, place)? else {
        return Ok(false);
    };
    let avatar = &ctx.avatars[index];
    let room = avatar.daily_budget.saturating_sub(avatar.spent_today);
    let wallet = ctx.wallets.get(&avatar.account_id).copied().unwrap_or(0);
    Ok(price.centi() <= room && price.centi() <= wallet)
}

fn quote(ctx: &CityCtx, index: usize, place: &Place) -> anyhow::Result<Option<Coins>> {
    let Some(category) = place.category else {
        return Ok(None);
    };
    let Some(spec) = ctx
        .config
        .bundle()
        .businesses
        .categories
        .get(category.as_str())
    else {
        return Ok(None);
    };
    let mut factor = price_factor(place.price_level, &ctx.config) * ctx.city.price_index;
    let visits = ctx
        .familiarity
        .get(&ctx.avatars[index].account_id)
        .and_then(|rows| rows.get(&place.id))
        .map_or(0, |state| u32::try_from(state.visits.max(0)).unwrap_or(0));
    if rules::familiarity_level(visits, &ctx.config) >= 2 {
        factor *= ctx.config.bundle().bond.regular_perks.price_mult;
    }
    let amount = spec.base_ticket * factor;
    if !amount.is_finite() || amount < 0.0 {
        anyhow::bail!("negative ticket price");
    }
    Ok(Some(Coins::from_coins_f64(amount)?))
}

fn price_factor(level: PriceLevel, config: &CompiledBundle) -> f64 {
    let levels = &config.bundle().businesses.price_levels;
    match level {
        PriceLevel::Budget => levels.budget,
        PriceLevel::Standard => levels.standard,
        PriceLevel::Premium => levels.premium,
    }
}

/// Buys the visit and applies its effects. False when the purchase was not
/// made: the payer's balance did not cover it, or the post could not get its
/// locks this hour. Nothing has changed then.
async fn pay_and_restore(
    ctx: &mut CityCtx,
    index: usize,
    place: &Place,
    kind: ActivityKind,
    until: chrono::DateTime<Utc>,
) -> anyhow::Result<bool> {
    let price = quote(ctx, index, place)?.ok_or_else(|| anyhow::anyhow!("place has no ticket"))?;
    let account = ctx.avatars[index].account_id;
    let category = place.category.map(|value| value.as_str().to_owned());
    let place_id = place.id.clone();
    let business = place.business_id;
    let owner = place.owner;
    let lon = place.lon;
    let lat = place.lat;
    let debit = Coins::from_centi(
        price
            .centi()
            .checked_neg()
            .ok_or_else(|| anyhow::anyhow!("price overflow"))?,
    );
    let (purchase, payee) = match owner {
        Some(owner) => (LedgerKind::Purchase, LedgerAccount::Player(owner)),
        None => (LedgerKind::NpcPurchase, LedgerAccount::Burn),
    };
    let seq = ctx.next_charge_seq(purchase, account);
    let extra = format!("{account}:{seq}");
    let lines = [(LedgerAccount::Player(account), debit), (payee, price)];
    if ctx
        .charge("routine_spending", purchase, &extra, &lines)
        .await?
        != Charged::Paid
    {
        return Ok(false);
    }
    if owner.is_some() {
        if let Some(id) = business {
            *ctx.player_customers.entry(id).or_insert(0) += 1;
            *ctx.player_spend.entry(id).or_insert(0) += price.centi();
        }
        if let Some(category) = place.category {
            *ctx.avatar_visits.entry(category).or_insert(0) += 1;
        }
        ctx.metrics.player_spend_at_players = ctx
            .metrics
            .player_spend_at_players
            .saturating_add(price.centi());
    } else {
        ctx.metrics.player_spend_at_npc = ctx
            .metrics
            .player_spend_at_npc
            .saturating_add(price.centi());
    }
    {
        let avatar = &mut ctx.avatars[index];
        avatar.spent_today = avatar.spent_today.saturating_add(price.centi());
        avatar.dirty = true;
    }
    restore_visit(ctx, index, &place_id, category.as_deref()).await?;
    let mood = rules::mood(ctx.avatars[index].needs, &ctx.config).as_str();
    set_step(ctx, index, kind, Some(place_id.clone()), lon, lat, until);
    let account = ctx.avatars[index].account_id;
    ctx.push_diary(
        account,
        json!({
            "k": "visit",
            "place": place_id,
            "cat": category.unwrap_or_else(|| String::from("place")),
            "price": price.centi(),
            "mood": mood,
        }),
    );
    Ok(true)
}

async fn restore_visit(
    ctx: &mut CityCtx,
    index: usize,
    place_id: &str,
    category: Option<&str>,
) -> anyhow::Result<()> {
    let account = ctx.avatars[index].account_id;
    let old_visits = ctx
        .familiarity
        .get(&account)
        .and_then(|rows| rows.get(place_id))
        .map_or(0, |state| u32::try_from(state.visits.max(0)).unwrap_or(0));
    let old_level = rules::familiarity_level(old_visits, &ctx.config);
    let mut food = 0.0;
    let mut fun = 0.0;
    let mut rest = 0.0;
    if let Some(category) =
        category.and_then(|value| ctx.config.bundle().businesses.categories.get(value))
    {
        food = category.need.food;
        fun = category.need.fun;
        rest = category.need.rest;
    }
    if old_level >= 2 {
        fun += ctx.config.bundle().bond.regular_perks.fun_bonus;
    }
    if choice_match(ctx, account, place_id) {
        food += ctx.config.bundle().bond.choices.boost.food;
        fun += ctx.config.bundle().bond.choices.boost.fun;
    }
    ctx.avatars[index].needs = restore(ctx.avatars[index].needs, food, rest, fun);
    let new_visits = old_visits.saturating_add(1);
    let new_level = rules::familiarity_level(new_visits, &ctx.config);
    let at = ctx.hour.start();
    store::bump_familiarity(&mut ctx.tx, account.as_uuid(), place_id, new_level, at).await?;
    ctx.familiarity.entry(account).or_default().insert(
        place_id.to_owned(),
        crate::ctx::VisitState {
            visits: i32::try_from(new_visits).unwrap_or(i32::MAX),
            level: new_level,
        },
    );
    if new_level > old_level {
        ctx.push_notify(
            account,
            "familiarity",
            json!({ "place_id": place_id, "level": new_level }),
        );
    }
    grant_stamp(ctx, index, place_id).await?;
    Ok(())
}

fn choice_match(ctx: &CityCtx, account: AccountId, place_id: &str) -> bool {
    let morning = ctx.config.bundle().bond.choices.morning_hour;
    let evening = ctx.config.bundle().bond.choices.evening_hour;
    let slot = if ctx.local.hour == morning {
        Some("morning")
    } else if ctx.local.hour == evening {
        Some("evening")
    } else {
        None
    };
    slot.is_some_and(|slot| {
        ctx.choices
            .get(&(account, slot.to_owned()))
            .is_some_and(|chosen| chosen == place_id)
    })
}

async fn grant_stamp(ctx: &mut CityCtx, index: usize, place_id: &str) -> anyhow::Result<()> {
    let Some(place) = find_place(&ctx.places, place_id).cloned() else {
        return Ok(());
    };
    let Some(stamp) = stamp_id(&place) else {
        return Ok(());
    };
    if !ctx
        .config
        .bundle()
        .bond
        .passport
        .stamps
        .iter()
        .any(|item| item == &stamp)
    {
        return Ok(());
    }
    let account = ctx.avatars[index].account_id;
    if ctx
        .stamps
        .get(&account)
        .is_some_and(|held| held.contains(&stamp))
    {
        return Ok(());
    }
    let was_complete = ctx
        .stamps
        .get(&account)
        .is_some_and(|held| rules::passport_complete(held, &ctx.config));
    let city = ctx.city.id.get();
    if !store::insert_stamp(&mut ctx.tx, account.as_uuid(), city, &stamp).await? {
        return Ok(());
    }
    ctx.stamps.entry(account).or_default().insert(stamp.clone());
    ctx.push_notify(account, "stamp", json!({ "city_id": city, "stamp": stamp }));
    let complete = ctx
        .stamps
        .get(&account)
        .is_some_and(|held| rules::passport_complete(held, &ctx.config));
    if complete && !was_complete {
        let reward = ctx.config.bundle().bond.passport.reward_coins()?;
        let debit = Coins::from_centi(
            reward
                .centi()
                .checked_neg()
                .ok_or_else(|| anyhow::anyhow!("stamp reward overflow"))?,
        );
        ctx.ledger
            .add(LedgerKind::StampReward, "", LedgerAccount::Mint, debit);
        ctx.ledger.add(
            LedgerKind::StampReward,
            "",
            LedgerAccount::Player(account),
            reward,
        );
        ctx.credit_wallet(account, reward);
    }
    Ok(())
}

fn stamp_id(place: &Place) -> Option<String> {
    if let Some(category) = place.category {
        return Some(category.as_str().to_owned());
    }
    if let Some(civic) = place.civic_kind {
        return Some(civic.as_str().to_owned());
    }
    if place.osm_value == "viewpoint" {
        return Some(String::from("viewpoint"));
    }
    if place.outdoor {
        return Some(String::from("park"));
    }
    None
}

fn soup(ctx: &mut CityCtx, index: usize, until: chrono::DateTime<Utc>) {
    let food = ctx.config.bundle().needs.soup_kitchen.food_restore;
    ctx.avatars[index].needs = restore(ctx.avatars[index].needs, food, 0.0, 0.0);
    let lon = ctx.avatars[index].lon;
    let lat = ctx.avatars[index].lat;
    set_step(
        ctx,
        index,
        ActivityKind::Breakfast,
        Some(String::from("soup_kitchen")),
        lon,
        lat,
        until,
    );
    let account = ctx.avatars[index].account_id;
    ctx.push_diary(
        account,
        json!({ "k": "visit", "place": "soup_kitchen", "cat": "soup", "price": 0 }),
    );
}

fn set_step(
    ctx: &mut CityCtx,
    index: usize,
    kind: ActivityKind,
    place: Option<String>,
    lon: f64,
    lat: f64,
    until: chrono::DateTime<Utc>,
) {
    let avatar = &mut ctx.avatars[index];
    avatar.activity_kind = Some(kind);
    avatar.activity_place = place;
    avatar.activity_lon = lon;
    avatar.activity_lat = lat;
    avatar.activity_until = Some(until);
    if matches!(
        kind,
        ActivityKind::Breakfast
            | ActivityKind::Lunch
            | ActivityKind::Dinner
            | ActivityKind::Hobby
            | ActivityKind::Shopping
            | ActivityKind::Nudge
            | ActivityKind::Work
    ) && (lon - avatar.lon).abs() + (lat - avatar.lat).abs() > f64::EPSILON
    {
        avatar.lon = lon;
        avatar.lat = lat;
    }
    avatar.dirty = true;
}

fn step_position(ctx: &CityCtx, index: usize, kind: ActivityKind) -> (f64, f64) {
    let avatar = &ctx.avatars[index];
    if kind == ActivityKind::Work {
        if let Some(id) = avatar.workplace_poi_id.as_deref()
            && let Some(place) = find_place(&ctx.places, id)
        {
            return (place.lon, place.lat);
        }
        if let Some(id) = avatar.workplace_business_id
            && let Some(place) = ctx
                .places
                .iter()
                .find(|place| place.business_id == Some(id))
        {
            return (place.lon, place.lat);
        }
    }
    if kind == ActivityKind::Sleep
        && let Some(plot) = avatar.home_plot_id.as_deref()
        && let Some((lon, lat)) = ctx.home_centroids.get(plot)
    {
        return (*lon, *lat);
    }
    (avatar.lon, avatar.lat)
}

fn find_place<'a>(places: &'a [Place], id: &str) -> Option<&'a Place> {
    places.iter().find(|place| place.id == id)
}

async fn record_meetings(ctx: &mut CityCtx, visits: &[(AccountId, String)]) -> anyhow::Result<()> {
    let mut by_place: HashMap<&str, Vec<AccountId>> = HashMap::new();
    for (account, place) in visits {
        by_place.entry(place.as_str()).or_default().push(*account);
    }
    for (place, mut people) in by_place {
        people.sort();
        people.dedup();
        for left in 0..people.len() {
            for right in (left + 1)..people.len() {
                meet(ctx, people[left], people[right], place).await?;
            }
        }
    }
    Ok(())
}

async fn meet(
    ctx: &mut CityCtx,
    first: AccountId,
    second: AccountId,
    place: &str,
) -> anyhow::Result<()> {
    let (a, b) = if first.as_uuid() < second.as_uuid() {
        (first, second)
    } else {
        (second, first)
    };
    let old = ctx.friendships.get(&(a, b)).map_or(0, |state| state.meets);
    let old_meets = u32::try_from(old.max(0)).unwrap_or(0);
    let new_meets = old_meets.saturating_add(1);
    let level = rules::friendship_level(new_meets, &ctx.config);
    let old_level = rules::friendship_level(old_meets, &ctx.config);
    store::bump_friendship(
        &mut ctx.tx,
        a.as_uuid(),
        b.as_uuid(),
        level,
        ctx.hour.start(),
    )
    .await?;
    ctx.friendships.insert(
        (a, b),
        crate::ctx::FriendState {
            meets: i32::try_from(new_meets).unwrap_or(i32::MAX),
            level,
        },
    );
    if level > old_level {
        ctx.push_notify(
            a,
            "friend",
            json!({ "account_id": b.as_uuid(), "level": level }),
        );
        ctx.push_notify(
            b,
            "friend",
            json!({ "account_id": a.as_uuid(), "level": level }),
        );
    }
    ctx.push_diary(
        a,
        json!({ "k": "met", "account_id": b.as_uuid(), "place": place, "level": level }),
    );
    ctx.push_diary(
        b,
        json!({ "k": "met", "account_id": a.as_uuid(), "place": place, "level": level }),
    );
    Ok(())
}
