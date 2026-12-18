//! Avatar intents: nudge, travel, training, choices, diary, and the bond.

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use serde::Serialize;
use serde_json::Value;
use terra_core::cel::CompiledBundle;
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
    travel: Option<TravelOut>,
    /// Game time when this was built, and how many game seconds pass per
    /// real second, so the client can place a trip on its own clock.
    server_now: DateTime<Utc>,
    clock_rate: u32,
}

/// A trip with the destination's name, so the client can say where to.
#[derive(Debug, Serialize)]
struct TravelOut {
    #[serde(flatten)]
    state: TravelState,
    city_name: Option<String>,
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
    let from = current_position(&avatar, host::now(state));
    let city = destination(&mut store, body.to_city_id).await?;
    let offers = econ.travel(from, (city.lon, city.lat))?;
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
    travel_in(&mut store, &compiled, &econ, account, idem, &body, now).await?;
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
    patch_in(&mut store, &econ, account, &body, host::now(state)).await?;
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
    settle_arrival(store, &compiled, account, host::now(state)).await?;
    let avatar = load_avatar(store, account).await?;
    let mood = econ.mood(avatar.needs)?;
    let workplace = workplace_json(store, &econ, &avatar).await?;
    let training = avatar.training.as_ref().map(|training| TrainingOut {
        profession: training.profession.clone(),
        school_poi: training.school_poi.clone(),
        until: training.until,
    });
    let travel = match &avatar.travel {
        Some(state) => Some(TravelOut {
            city_name: store.city(state.to_city).await?.map(|city| city.name),
            state: state.clone(),
        }),
        None => None,
    };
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
        travel,
        server_now: host::now(state),
        clock_rate: state.clock.acceleration(),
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
    let mut avatar = lock_settled(store, econ.compiled(), account, now).await?;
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

/// Where the avatar is at `now`: the great-circle point of an unfinished
/// trip, the destination of a finished one, or the stored position.
pub(crate) fn current_position(avatar: &AvatarSnap, now: DateTime<Utc>) -> (f64, f64) {
    match &avatar.travel {
        Some(travel) => position_at(travel, now),
        None => (avatar.lon, avatar.lat),
    }
}

/// The point `now` falls on along `travel`, clamped to its endpoints. The
/// route is the great circle between them, the same line the fare distance
/// (haversine) follows, and the client draws it the same way.
pub(crate) fn position_at(travel: &TravelState, now: DateTime<Utc>) -> (f64, f64) {
    let total = (travel.arrive - travel.depart).num_milliseconds();
    let done = (now - travel.depart).num_milliseconds();
    if total <= 0 || done >= total {
        return (travel.to.0, travel.to.1);
    }
    if done <= 0 {
        return (travel.from.0, travel.from.1);
    }
    // Both are small millisecond counts, so the f64 ratio is exact enough.
    #[allow(clippy::cast_precision_loss)]
    let u = done as f64 / total as f64;
    great_circle_point((travel.from.0, travel.from.1), (travel.to.0, travel.to.1), u)
}

fn unit_vector(lon: f64, lat: f64) -> [f64; 3] {
    let (lon, lat) = (lon.to_radians(), lat.to_radians());
    [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()]
}

/// The point a fraction `u` (0..=1) of the way along the great circle from
/// `from` to `to`, both `(lon, lat)` degrees. Spherical interpolation, so a
/// trip across the antimeridian or over a pole stays on the shortest route.
pub(crate) fn great_circle_point(from: (f64, f64), to: (f64, f64), u: f64) -> (f64, f64) {
    let a = unit_vector(from.0, from.1);
    let b = unit_vector(to.0, to.1);
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let sin_omega = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
    if sin_omega < 1e-12 {
        // The same point, or exactly opposite points with no single route.
        return (
            from.0 + (to.0 - from.0) * u,
            from.1 + (to.1 - from.1) * u,
        );
    }
    let omega = sin_omega.atan2(dot);
    let wa = ((1.0 - u) * omega).sin() / omega.sin();
    let wb = (u * omega).sin() / omega.sin();
    let v = [
        wa * a[0] + wb * b[0],
        wa * a[1] + wb * b[1],
        wa * a[2] + wb * b[2],
    ];
    let lat = v[2].atan2(v[0].hypot(v[1])).to_degrees();
    let lon = v[1].atan2(v[0]).to_degrees();
    (lon, lat)
}

/// Completes a trip whose own arrival time has passed: the avatar is at the
/// destination city centre with no travel and no routine step. Returns the
/// city it arrived in, or `None` when there was nothing to complete. Only the
/// snapshot changes; [`arrival_effects`] does the writes around it.
pub(crate) fn apply_arrival(avatar: &mut AvatarSnap, now: DateTime<Utc>) -> Option<CityId> {
    let travel = avatar.travel.as_ref().filter(|t| t.arrive <= now)?;
    let (to, city) = (travel.to, travel.to_city);
    avatar.city_id = city;
    avatar.lon = to.0;
    avatar.lat = to.1;
    avatar.travel = None;
    avatar.activity = None;
    Some(city)
}

/// What the tick does when a traveller arrives: the city gets its state and
/// joins the active list, and the player gets the notification and the diary
/// fact (on the destination's local date). Whoever completes the trip does
/// this once: the api under the row lock, or the tick when its own
/// compare-and-set on the position applied.
async fn arrival_effects(
    store: &mut Store<'_>,
    compiled: &CompiledBundle,
    account: AccountId,
    city: CityId,
    now: DateTime<Utc>,
) -> Result<(), ApiError> {
    store
        .activate_city(city, &crate::civic::city_defaults(compiled.bundle()))
        .await?;
    store
        .notify(
            account,
            "arrived",
            serde_json::json!({ "city_id": city.get() }),
        )
        .await?;
    let tz = store
        .city(city)
        .await?
        .map_or_else(|| String::from("UTC"), |row| row.tz);
    let day = rules::local_date(now, &tz)?;
    store
        .diary_fact(
            account,
            day,
            serde_json::json!({ "k": "arrived", "city_id": city.get() }),
        )
        .await
}

/// Locks the avatar row and completes an arrived trip under that lock, saving
/// it, so every action works on the settled avatar and the effects happen
/// once. The caller keeps the returned snapshot and saves its own changes.
async fn lock_settled(
    store: &mut Store<'_>,
    compiled: &CompiledBundle,
    account: AccountId,
    now: DateTime<Utc>,
) -> Result<AvatarSnap, ApiError> {
    let mut avatar = store
        .avatar_for_update(account)
        .await?
        .ok_or(ApiError::NotFound)?;
    if let Some(city) = apply_arrival(&mut avatar, now) {
        arrival_effects(store, compiled, account, city, now).await?;
        store.save_avatar(&avatar).await?;
    }
    Ok(avatar)
}

/// Arrival at the trip's own time, not at the end of the game hour: the tick
/// still completes trips as a backstop, but a read or an action that finds an
/// arrived trip settles it first.
async fn settle_arrival(
    store: &mut Store<'_>,
    compiled: &CompiledBundle,
    account: AccountId,
    now: DateTime<Utc>,
) -> Result<(), ApiError> {
    let due = store
        .avatar(account)
        .await?
        .is_some_and(|avatar| avatar.travel.as_ref().is_some_and(|t| t.arrive <= now));
    if due {
        lock_settled(store, compiled, account, now).await?;
    }
    Ok(())
}

/// Settles an arrived trip on its own, for reads outside this module.
pub(crate) async fn settle(state: &AppState, account: AccountId) -> Result<(), ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    settle_arrival(&mut store, &compiled, account, host::now(state)).await?;
    store.commit().await
}

/// Books a trip from wherever the avatar is now. A trip in progress is
/// redirected: the avatar leaves from its interpolated position, the fare
/// already paid is not refunded, and the new fare is charged in full for the
/// remaining distance. A request that quoted a price (`max_fare`) is refused
/// with `price_changed` when the booking would cost more. A retry with the
/// same idempotency key finds its own trip (or its ledger row) and changes
/// nothing.
async fn travel_in(
    store: &mut Store<'_>,
    compiled: &CompiledBundle,
    econ: &Econ<'_>,
    account: AccountId,
    idem: Uuid,
    body: &TravelRequest,
    now: DateTime<Utc>,
) -> Result<(), ApiError> {
    // The row lock makes a second request wait for the first and see its
    // travel state, so the state read below is reliable.
    let mut avatar = store
        .avatar_for_update(account)
        .await?
        .ok_or(ApiError::NotFound)?;
    if avatar.travel.as_ref().is_some_and(|t| t.idem == Some(idem)) {
        return Ok(());
    }
    // Nothing is written until the fare is charged: a replay returns above or
    // at the charge below and leaves the row as it found it.
    let arrived = apply_arrival(&mut avatar, now);
    if let Some(travel) = avatar.travel.take() {
        let (lon, lat) = position_at(&travel, now);
        avatar.lon = lon;
        avatar.lat = lat;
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
        .ok_or(ApiError::ModeUnavailable)?;
    if body.max_fare.is_some_and(|max| offer.fare > max) {
        return Err(ApiError::PriceChanged);
    }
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
    if let Some(done) = arrived {
        arrival_effects(store, compiled, account, done, now).await?;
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
        idem: Some(idem),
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
    let mut avatar = lock_settled(store, econ.compiled(), account, now).await?;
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
    now: DateTime<Utc>,
) -> Result<(), ApiError> {
    let mut avatar = lock_settled(store, econ.compiled(), account, now).await?;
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
    let mut avatar = lock_settled(store, econ.compiled(), account, now).await?;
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

#[cfg(test)]
mod travel_tests {
    use super::*;
    use terra_core::domain::TravelMode;

    fn trip_between(from: (f64, f64), to: (f64, f64)) -> TravelState {
        let depart = DateTime::parse_from_rfc3339("2026-12-17T12:00:00Z")
            .expect("time")
            .with_timezone(&Utc);
        TravelState {
            from: LonLat(from.0, from.1),
            to: LonLat(to.0, to.1),
            to_city: CityId::new(7),
            mode: TravelMode::Train,
            depart,
            arrive: depart + TimeDelta::seconds(100),
            idem: None,
        }
    }

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
    }

    #[test]
    fn position_follows_the_great_circle_and_clamps() {
        let t = trip_between((0.0, 0.0), (90.0, 0.0));
        assert_eq!(position_at(&t, t.depart - TimeDelta::seconds(5)), (0.0, 0.0));
        assert!(close(position_at(&t, t.depart + TimeDelta::seconds(50)), (45.0, 0.0)));
        assert_eq!(position_at(&t, t.arrive), (90.0, 0.0));
        assert_eq!(position_at(&t, t.arrive + TimeDelta::hours(2)), (90.0, 0.0));
    }

    #[test]
    fn zero_length_trip_is_at_the_destination() {
        let mut t = trip_between((10.0, 40.0), (20.0, 50.0));
        t.arrive = t.depart;
        assert_eq!(position_at(&t, t.depart), (20.0, 50.0));
    }

    #[test]
    fn crossing_the_antimeridian_stays_on_the_short_way() {
        let mid = great_circle_point((170.0, 10.0), (-170.0, 10.0), 0.5);
        assert!((mid.0.abs() - 180.0).abs() < 1e-6, "{mid:?}");
        assert!(mid.1 > 10.0, "great circle bulges poleward: {mid:?}");
        let quarter = great_circle_point((170.0, 0.0), (-170.0, 0.0), 0.25);
        assert!(close(quarter, (175.0, 0.0)), "{quarter:?}");
    }

    #[test]
    fn a_high_latitude_trip_goes_over_the_pole() {
        let mid = great_circle_point((0.0, 80.0), (180.0, 80.0), 0.5);
        assert!((mid.1 - 90.0).abs() < 1e-6, "{mid:?}");
    }

    #[test]
    fn tokyo_to_san_francisco_is_not_a_straight_line_on_the_map() {
        let tokyo = (139.69, 35.69);
        let sf = (-122.42, 37.77);
        let mid = great_circle_point(tokyo, sf, 0.5);
        assert!(mid.1 > 45.0, "{mid:?}");
        let total = rules::distance_m(tokyo, sf);
        let split = rules::distance_m(tokyo, mid) + rules::distance_m(mid, sf);
        assert!((split - total).abs() < 1.0, "{split} vs {total}");
        assert!((rules::distance_m(tokyo, mid) - total / 2.0).abs() < 1.0);
    }

    #[test]
    fn identical_endpoints_do_not_divide_by_zero() {
        assert!(close(great_circle_point((5.0, 5.0), (5.0, 5.0), 0.5), (5.0, 5.0)));
    }
}
