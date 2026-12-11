//! Avatar intents: nudge, travel, training, choices, diary, and the bond.

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use serde::Serialize;
use serde_json::Value;
use terra_core::domain::{
    AccountId, ActivityKind, BusinessId, CityId, CivicKind, DailySlot, Hobby, Housing, LonLat,
    PlotId, PoiId, Training, TravelMode, TravelState,
};
use uuid::Uuid;

use crate::business::econ::Econ;
use crate::business::fail;
use crate::business::host;
use crate::business::logic::business_name;
use crate::business::model::{
    AvatarSnap, ChoiceOption, ChosenOut, DiaryDay, FriendOut, NudgeRequest, PassportOut,
    PatchAvatarRequest, PlaceOut, QuoteOut, SlotOut, TrainingRequest, TravelRequest,
};
use crate::business::rules;
use crate::business::store::Store;
use crate::error::ApiError;
use crate::state::AppState;

/// Avatar JSON, including mood from the needs rules.
#[derive(Debug, Serialize)]
struct AvatarOut {
    city_id: CityId,
    lon: f64,
    lat: f64,
    housing: Housing,
    home_plot_id: Option<PlotId>,
    profession: String,
    seniority: terra_core::domain::Seniority,
    hours_worked: i32,
    training: Option<TrainingOut>,
    workplace: Option<Value>,
    needs: terra_core::domain::Needs,
    mood: terra_core::domain::Mood,
    traits: terra_core::domain::Traits,
    hobbies: Vec<Hobby>,
    daily_budget: i64,
    activity: Option<Value>,
    travel: Option<TravelState>,
}

#[derive(Debug, Serialize)]
struct TrainingOut {
    profession: String,
    school_poi: PoiId,
    until: DateTime<Utc>,
}

/// `GET /avatar`.
pub(crate) async fn get_avatar(state: &AppState, account: AccountId) -> Result<Value, ApiError> {
    let mut store = Store::begin(state).await?;
    let view = view_of(&mut store, state, account).await?;
    store.commit().await?;
    Ok(view)
}

/// Publishes `player.<id>.state` with the avatar. Best effort.
pub(crate) async fn publish(state: &AppState, account: AccountId) {
    let mut store = match Store::begin(state).await {
        Ok(store) => store,
        Err(err) => {
            tracing::warn!(%account, %err, "avatar state was not published");
            return;
        }
    };
    let view = match view_of(&mut store, state, account).await {
        Ok(view) => view,
        Err(err) => {
            tracing::warn!(%account, %err, "avatar state was not published");
            return;
        }
    };
    if let Err(err) = store.commit().await {
        tracing::warn!(%account, %err, "avatar state was not published");
        return;
    }
    crate::events::player_state(state, account, serde_json::json!({ "avatar": view })).await;
}

/// Sends the avatar to a nearby place. The tick resolves the visit.
pub(crate) async fn nudge(
    state: &AppState,
    account: AccountId,
    _idem: Uuid,
    body: NudgeRequest,
) -> Result<Value, ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    let now = host::now(state);
    nudge_in(&mut store, &econ, account, &body.place_id, now).await?;
    let view = view_of(&mut store, state, account).await?;
    store.commit().await?;
    crate::events::player_state(state, account, serde_json::json!({ "avatar": view })).await;
    Ok(view)
}

/// Quotes every mode the distance allows.
pub(crate) async fn travel_quote(
    state: &AppState,
    account: AccountId,
    body: TravelRequest,
) -> Result<Vec<QuoteOut>, ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    let avatar = load_avatar(&mut store, account).await?;
    let city = destination(&mut store, body.to_city_id).await?;
    let offers = econ.travel((avatar.lon, avatar.lat), (city.lon, city.lat))?;
    store.commit().await?;
    Ok(offers
        .into_iter()
        .map(|offer| QuoteOut {
            mode: offer.mode,
            fare: offer.fare,
            duration_s: offer.duration_s,
        })
        .collect())
}

/// Pays the fare and sets the arrival time.
pub(crate) async fn travel(
    state: &AppState,
    account: AccountId,
    idem: Uuid,
    body: TravelRequest,
) -> Result<Value, ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    let now = host::now(state);
    travel_in(&mut store, &econ, account, idem, &body, now).await?;
    let view = view_of(&mut store, state, account).await?;
    store.commit().await?;
    crate::events::player_state(state, account, serde_json::json!({ "avatar": view })).await;
    Ok(view)
}

/// Enrols at the nearest matching school and burns the fee.
pub(crate) async fn train(
    state: &AppState,
    account: AccountId,
    idem: Uuid,
    body: TrainingRequest,
) -> Result<Value, ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    let now = host::now(state);
    train_in(&mut store, &econ, account, idem, &body.profession, now).await?;
    let view = view_of(&mut store, state, account).await?;
    store.commit().await?;
    crate::events::player_state(state, account, serde_json::json!({ "avatar": view })).await;
    Ok(view)
}

/// Updates hobbies and the daily budget.
pub(crate) async fn patch_avatar(
    state: &AppState,
    account: AccountId,
    _idem: Uuid,
    body: PatchAvatarRequest,
) -> Result<Value, ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    patch_in(&mut store, &econ, account, &body).await?;
    let view = view_of(&mut store, state, account).await?;
    store.commit().await?;
    crate::events::player_state(state, account, serde_json::json!({ "avatar": view })).await;
    Ok(view)
}

/// Today's two slots. A second call on the same local day returns the same options.
pub(crate) async fn choices(
    state: &AppState,
    account: AccountId,
) -> Result<Vec<SlotOut>, ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    let now = host::now(state);
    let slots = choices_in(&mut store, &econ, account, now).await?;
    store.commit().await?;
    Ok(slots)
}

/// Stores the choice and steps the matching trait.
pub(crate) async fn choose(
    state: &AppState,
    account: AccountId,
    _idem: Uuid,
    slot: &str,
    option_id: &str,
) -> Result<ChosenOut, ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    let now = host::now(state);
    let chosen = choose_in(&mut store, &econ, account, slot, option_id, now).await?;
    store.commit().await?;
    crate::avatar::publish(state, account).await;
    Ok(chosen)
}

/// Raw diary facts, newest day first, at most 30 days.
pub(crate) async fn diary(
    state: &AppState,
    account: AccountId,
    days: Option<u32>,
) -> Result<Vec<DiaryDay>, ApiError> {
    let days = days.unwrap_or(7);
    if days == 0 || days > 30 {
        return Err(fail::validation("days"));
    }
    let mut store = Store::begin(state).await?;
    let avatar = load_avatar(&mut store, account).await?;
    let city = store
        .city(avatar.city_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let today = rules::local_date(host::now(state), &city.tz)?;
    let span = i64::from(days.saturating_sub(1));
    let from = today
        .checked_sub_signed(TimeDelta::days(span))
        .unwrap_or(today);
    let rows = store.diary(account, from).await?;
    store.commit().await?;
    Ok(rows)
}

/// Familiar places, most visited first.
pub(crate) async fn places(
    state: &AppState,
    account: AccountId,
) -> Result<Vec<PlaceOut>, ApiError> {
    let mut store = Store::begin(state).await?;
    let rows = store.places(account).await?;
    let mut out = Vec::with_capacity(rows.len());
    for (place, visits, level) in rows {
        let Some((name, category, lon, lat)) = store.locate(&place).await? else {
            continue;
        };
        let name = named(&mut store, state, account, &place, name).await?;
        out.push(PlaceOut {
            place_id: place,
            name,
            category,
            visits,
            level,
            lon,
            lat,
        });
    }
    store.commit().await?;
    Ok(out)
}

/// Stamps for one city. Defaults to the avatar's current city.
pub(crate) async fn passport(
    state: &AppState,
    account: AccountId,
    city_id: Option<i64>,
) -> Result<PassportOut, ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let avatar = load_avatar(&mut store, account).await?;
    let city = match city_id {
        Some(id) => CityId::new(id),
        None => avatar.city_id,
    };
    if store.city(city).await?.is_none() {
        return Err(ApiError::NotFound);
    }
    let have = store.stamps(account, city).await?;
    let catalog = &compiled.bundle().bond.passport.stamps;
    let stamps: Vec<String> = catalog
        .iter()
        .filter(|stamp| have.iter().any(|got| got == *stamp))
        .cloned()
        .collect();
    let completed = catalog
        .iter()
        .all(|stamp| have.iter().any(|got| got == stamp));
    store.commit().await?;
    Ok(PassportOut {
        city_id: city,
        stamps,
        total: catalog.len(),
        completed,
    })
}

/// Friendships at level 1 or above.
pub(crate) async fn friends(
    state: &AppState,
    account: AccountId,
) -> Result<Vec<FriendOut>, ApiError> {
    let mut store = Store::begin(state).await?;
    let rows = store.friends(account).await?;
    store.commit().await?;
    Ok(rows
        .into_iter()
        .map(|(account_id, display_name, level, meets)| FriendOut {
            account_id,
            display_name,
            level,
            meets,
        })
        .collect())
}

/// Leaves a player employer and returns to the nearest NPC workplace.
pub(crate) async fn quit(
    state: &AppState,
    account: AccountId,
    _idem: Uuid,
) -> Result<(), ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    let avatar = load_avatar(&mut store, account).await?;
    let Some(business_id) = avatar.workplace_business_id else {
        return Err(ApiError::Conflict);
    };
    crate::business::release(&mut store, &econ, business_id, account, false).await?;
    store.commit().await?;
    publish(state, account).await;
    Ok(())
}

async fn view_of(
    store: &mut Store<'_>,
    state: &AppState,
    account: AccountId,
) -> Result<Value, ApiError> {
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    let avatar = load_avatar(store, account).await?;
    let mood = econ.mood(avatar.needs)?;
    let workplace = workplace_json(store, &econ, &avatar).await?;
    let training = avatar.training.as_ref().map(|training| TrainingOut {
        profession: training.profession.clone(),
        school_poi: training.school_poi.clone(),
        until: training.until,
    });
    let view = AvatarOut {
        city_id: avatar.city_id,
        lon: avatar.lon,
        lat: avatar.lat,
        housing: avatar.housing,
        home_plot_id: avatar.home_plot_id.clone(),
        profession: avatar.profession.clone(),
        seniority: avatar.seniority,
        hours_worked: avatar.hours_worked,
        training,
        workplace,
        needs: avatar.needs,
        mood,
        traits: avatar.traits.clone(),
        hobbies: avatar.hobbies.clone(),
        daily_budget: avatar.daily_budget,
        activity: avatar.activity.clone(),
        travel: avatar.travel.clone(),
    };
    serde_json::to_value(view).map_err(fail::internal)
}

async fn workplace_json(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    avatar: &AvatarSnap,
) -> Result<Option<Value>, ApiError> {
    if let Some(id) = avatar.workplace_business_id {
        let Some(biz) = store.business(id).await? else {
            return Ok(None);
        };
        let locale = store
            .account(avatar.account_id)
            .await?
            .map_or_else(|| String::from("en"), |account| account.locale);
        return Ok(Some(serde_json::json!({
            "business_id": id.to_string(),
            "name": business_name(econ, &locale, &biz),
            "category": biz.category.as_str(),
        })));
    }
    if let Some(poi_id) = &avatar.workplace_poi_id {
        let Some(poi) = store.poi(poi_id).await? else {
            return Ok(None);
        };
        let category = poi
            .category
            .map(|item| item.to_string())
            .or_else(|| poi.civic_kind.map(|item| item.to_string()));
        return Ok(Some(serde_json::json!({
            "poi_id": poi_id.as_str(),
            "name": poi.name,
            "category": category,
        })));
    }
    Ok(None)
}

async fn nudge_in(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    account: AccountId,
    place_id: &str,
    now: DateTime<Utc>,
) -> Result<(), ApiError> {
    let mut avatar = load_avatar(store, account).await?;
    let city = store
        .city(avatar.city_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let today = rules::local_date(now, &city.tz)?;
    reset_day(&mut avatar, today);
    let limit = i32::try_from(econ.compiled().bundle().bond.nudges_per_day).unwrap_or(i32::MAX);
    if avatar.nudges_today >= limit {
        return Err(ApiError::Cooldown);
    }
    let (place_city, lon, lat) = resolve_place(store, place_id).await?;
    if place_city != avatar.city_id {
        return Err(ApiError::NotInCity);
    }
    let distance = rules::distance_m((avatar.lon, avatar.lat), (lon, lat));
    if distance > econ.compiled().bundle().bond.nudge_radius_m {
        return Err(fail::validation("place_id"));
    }
    let seconds = rules::walk_seconds(distance, econ.walk_kmh());
    let until = now
        .checked_add_signed(TimeDelta::seconds(seconds))
        .ok_or_else(|| fail::internal("nudge time overflow"))?;
    avatar.activity = Some(serde_json::json!({
        "kind": ActivityKind::Nudge.as_str(),
        "place_id": place_id,
        "lon": lon,
        "lat": lat,
        "until": until,
    }));
    avatar.nudges_today = avatar
        .nudges_today
        .checked_add(1)
        .ok_or_else(|| fail::internal("nudge count overflow"))?;
    store.save_avatar(&avatar).await
}

fn reset_day(avatar: &mut AvatarSnap, today: NaiveDate) {
    if avatar.spent_day != Some(today) {
        avatar.spent_day = Some(today);
        avatar.nudges_today = 0;
        avatar.spent_today = 0;
    }
}

async fn resolve_place(
    store: &mut Store<'_>,
    place_id: &str,
) -> Result<(CityId, f64, f64), ApiError> {
    if let Ok(poi_id) = PoiId::new(place_id)
        && let Some(poi) = store.poi(&poi_id).await?
    {
        return Ok((poi.city_id, poi.lon, poi.lat));
    }
    if let Ok(id) = place_id.parse::<BusinessId>()
        && let Some(biz) = store.business(id).await?
        && biz.status == terra_core::domain::BusinessStatus::Open
    {
        let plot = store.plot(&biz.plot_id).await?.ok_or(ApiError::NotFound)?;
        return Ok((biz.city_id, plot.lon, plot.lat));
    }
    Err(ApiError::NotFound)
}

async fn travel_in(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    account: AccountId,
    idem: Uuid,
    body: &TravelRequest,
    now: DateTime<Utc>,
) -> Result<(), ApiError> {
    // The row lock makes a second request wait for the first and see its
    // travel state, so the check below is reliable.
    let mut avatar = store
        .avatar_for_update(account)
        .await?
        .ok_or(ApiError::NotFound)?;
    if avatar.travel.is_some() {
        return Err(ApiError::Conflict);
    }
    let mode = body
        .mode
        .as_deref()
        .ok_or_else(|| fail::validation("mode"))?
        .parse::<TravelMode>()
        .map_err(|_| fail::validation("mode"))?;
    let city = destination(store, body.to_city_id).await?;
    let offers = econ.travel((avatar.lon, avatar.lat), (city.lon, city.lat))?;
    let offer = offers
        .iter()
        .find(|item| item.mode == mode)
        .ok_or_else(|| fail::validation("mode"))?;
    let charged = store
        .charge(
            account,
            offer.fare,
            idem,
            terra_core::domain::LedgerKind::TravelFare,
            avatar.city_id,
        )
        .await?;
    if !charged {
        // Another attempt of this request already paid and set off.
        return Ok(());
    }
    let arrive = now
        .checked_add_signed(TimeDelta::seconds(offer.duration_s))
        .ok_or_else(|| fail::internal("arrival time overflow"))?;
    avatar.travel = Some(TravelState {
        from: LonLat(avatar.lon, avatar.lat),
        to: LonLat(city.lon, city.lat),
        to_city: city.city_id,
        mode,
        depart: now,
        arrive,
    });
    store.save_avatar(&avatar).await
}

async fn train_in(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    account: AccountId,
    idem: Uuid,
    profession_id: &str,
    now: DateTime<Utc>,
) -> Result<(), ApiError> {
    let mut avatar = store
        .avatar_for_update(account)
        .await?
        .ok_or(ApiError::NotFound)?;
    if avatar.training.is_some() {
        return Err(ApiError::Conflict);
    }
    let profession = econ
        .profession(profession_id)
        .ok_or_else(|| fail::validation("profession"))?;
    if profession.id == avatar.profession {
        return Err(fail::validation("profession"));
    }
    let school_kind = Econ::school_kind(profession.education);
    let fee = econ.training_fee(profession.training_days)?;
    let days = profession.training_days;
    let school = nearest_school(store, avatar.lon, avatar.lat, school_kind).await?;
    let charged = store
        .charge(
            account,
            fee,
            idem,
            terra_core::domain::LedgerKind::EducationFee,
            avatar.city_id,
        )
        .await?;
    if !charged {
        return Ok(());
    }
    let until = now
        .checked_add_signed(TimeDelta::days(i64::from(days)))
        .ok_or_else(|| fail::internal("training end overflow"))?;
    avatar.training = Some(Training {
        profession: profession.id.clone(),
        school_poi: school,
        until,
        fee_paid: true,
    });
    store.save_avatar(&avatar).await
}

async fn nearest_school(
    store: &mut Store<'_>,
    lon: f64,
    lat: f64,
    kind: CivicKind,
) -> Result<PoiId, ApiError> {
    let pois = store.pois_within(lon, lat, rules::SCHOOL_RADIUS_M).await?;
    pois.into_iter()
        .find(|poi| poi.civic_kind == Some(kind))
        .map(|poi| poi.poi_id)
        .ok_or(ApiError::NotFound)
}

async fn patch_in(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    account: AccountId,
    body: &PatchAvatarRequest,
) -> Result<(), ApiError> {
    let mut avatar = load_avatar(store, account).await?;
    if let Some(hobbies) = &body.hobbies {
        avatar.hobbies = parse_hobbies(econ, hobbies)?;
    }
    if let Some(budget) = body.daily_budget {
        if budget < 0 {
            return Err(fail::validation("daily_budget"));
        }
        let max = max_budget(store, econ, &avatar).await?;
        if budget > max {
            return Err(fail::validation("daily_budget"));
        }
        avatar.daily_budget = budget;
    }
    store.save_avatar(&avatar).await
}

fn parse_hobbies(econ: &Econ<'_>, hobbies: &[String]) -> Result<Vec<Hobby>, ApiError> {
    let max = usize::try_from(econ.compiled().bundle().bond.max_hobbies).unwrap_or(usize::MAX);
    if hobbies.len() > max {
        return Err(fail::validation("hobbies"));
    }
    let mut out = Vec::with_capacity(hobbies.len());
    for hobby in hobbies {
        let parsed = hobby.parse().map_err(|_| fail::validation("hobbies"))?;
        if out.contains(&parsed) {
            return Err(fail::validation("hobbies"));
        }
        out.push(parsed);
    }
    Ok(out)
}

async fn max_budget(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    avatar: &AvatarSnap,
) -> Result<i64, ApiError> {
    let hourly = if let Some(wage) = avatar.wage_override {
        wage
    } else {
        let profession = econ
            .profession(&avatar.profession)
            .ok_or_else(|| fail::internal("avatar profession is not in the bundle"))?;
        let city = store
            .city(avatar.city_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let reality = store.reality(&city.country).await?;
        let productivity = econ.productivity(avatar.needs, avatar.housing)?;
        econ.hourly_wage(
            profession,
            avatar.seniority,
            &reality,
            city.wage_index,
            productivity,
        )?
    };
    let share = econ.compiled().bundle().bond.budget.max_share_of_wage;
    rules::max_daily_budget(hourly, share).map_err(|_| fail::internal("budget cap"))
}

async fn choices_in(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    account: AccountId,
    now: DateTime<Utc>,
) -> Result<Vec<SlotOut>, ApiError> {
    let avatar = load_avatar(store, account).await?;
    let city = store
        .city(avatar.city_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let today = rules::local_date(now, &city.tz)?;
    let mut slots = Vec::with_capacity(2);
    for slot in [DailySlot::Morning, DailySlot::Evening] {
        let built = build_options(store, econ, account, &avatar, slot).await?;
        let (options, chosen) = store.ensure_choice(account, today, slot, built).await?;
        slots.push(SlotOut {
            slot,
            options,
            chosen,
        });
    }
    Ok(slots)
}

async fn build_options(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    account: AccountId,
    avatar: &AvatarSnap,
    slot: DailySlot,
) -> Result<Vec<ChoiceOption>, ApiError> {
    let anchor = anchor(store, avatar, slot).await?;
    let locale = store
        .account(account)
        .await?
        .map_or_else(|| String::from("en"), |row| row.locale);
    let radius = econ.compiled().bundle().bond.choice_radius_m;
    let limit = usize::try_from(econ.compiled().bundle().bond.choices.options).unwrap_or(3);
    let mut ranked = Vec::new();
    for mut candidate in store.candidates(avatar.city_id).await? {
        let (visits, _) = store.visits(account, &candidate.id).await?;
        candidate.visits = visits;
        if candidate.kind == "business"
            && let Ok(id) = candidate.id.parse::<BusinessId>()
            && let Some(biz) = store.business(id).await?
        {
            candidate.name = business_name(econ, &locale, &biz);
        }
        let distance = rules::distance_m(anchor, (candidate.lon, candidate.lat));
        if distance > radius {
            continue;
        }
        ranked.push((distance, candidate));
    }
    ranked.sort_by(|left, right| {
        left.0
            .partial_cmp(&right.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| left.1.id.cmp(&right.1.id))
    });
    ranked.truncate(limit);
    Ok(ranked
        .into_iter()
        .map(|(distance, candidate)| ChoiceOption {
            id: candidate.id,
            kind: candidate.kind,
            name: candidate.name,
            category: candidate.category,
            distance_m: distance,
            familiarity: econ.familiarity(candidate.visits),
            lon: candidate.lon,
            lat: candidate.lat,
        })
        .collect())
}

async fn anchor(
    store: &mut Store<'_>,
    avatar: &AvatarSnap,
    slot: DailySlot,
) -> Result<(f64, f64), ApiError> {
    if slot == DailySlot::Evening {
        if let Some(home) = &avatar.home_plot_id
            && let Some(plot) = store.plot(home).await?
        {
            return Ok((plot.lon, plot.lat));
        }
        return Ok((avatar.lon, avatar.lat));
    }
    if let Some(id) = avatar.workplace_business_id
        && let Some(biz) = store.business(id).await?
        && let Some(plot) = store.plot(&biz.plot_id).await?
    {
        return Ok((plot.lon, plot.lat));
    }
    if let Some(poi_id) = &avatar.workplace_poi_id
        && let Some(poi) = store.poi(poi_id).await?
    {
        return Ok((poi.lon, poi.lat));
    }
    Ok((avatar.lon, avatar.lat))
}

async fn choose_in(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    account: AccountId,
    slot_text: &str,
    option_id: &str,
    now: DateTime<Utc>,
) -> Result<ChosenOut, ApiError> {
    let slot = slot_text
        .parse::<DailySlot>()
        .map_err(|_| fail::validation("slot"))?;
    let mut avatar = load_avatar(store, account).await?;
    let city = store
        .city(avatar.city_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let today = rules::local_date(now, &city.tz)?;
    let built = build_options(store, econ, account, &avatar, slot).await?;
    let (options, chosen) = store.ensure_choice(account, today, slot, built).await?;
    if chosen.is_some() {
        return Err(ApiError::Conflict);
    }
    let option = options
        .iter()
        .find(|item| item.id == option_id)
        .ok_or_else(|| fail::validation("option_id"))?;
    if let Some(trait_kind) = econ
        .compiled()
        .bundle()
        .bond
        .trait_affinity
        .get(&option.category)
        .copied()
    {
        let step = econ.compiled().bundle().bond.choices.trait_step;
        let weight = rules::nudge_trait(avatar.traits.get(trait_kind), step);
        avatar.traits.0.insert(trait_kind, weight);
        store.save_avatar(&avatar).await?;
    }
    store.choose(account, today, slot, option_id).await?;
    Ok(ChosenOut {
        slot,
        chosen: option_id.to_owned(),
    })
}

async fn named(
    store: &mut Store<'_>,
    state: &AppState,
    account: AccountId,
    place: &str,
    fallback: String,
) -> Result<String, ApiError> {
    if let Ok(id) = place.parse::<BusinessId>()
        && let Some(biz) = store.business(id).await?
    {
        let compiled = host::bundle(state);
        let econ = Econ::new(&compiled);
        let locale = store
            .account(account)
            .await?
            .map_or_else(|| String::from("en"), |row| row.locale);
        return Ok(business_name(&econ, &locale, &biz));
    }
    Ok(fallback)
}

async fn destination(
    store: &mut Store<'_>,
    city_id: i64,
) -> Result<crate::business::model::CitySnap, ApiError> {
    store
        .city(CityId::new(city_id))
        .await?
        .ok_or(ApiError::NotFound)
}

async fn load_avatar(store: &mut Store<'_>, account: AccountId) -> Result<AvatarSnap, ApiError> {
    store.avatar(account).await?.ok_or(ApiError::NotFound)
}
