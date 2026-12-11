//! Business intents: open, read, retune, close, hire, and fire.
//!
//! Settings are written immediately. `effective_from` is the next game hour,
//! which is when the tick next reads them. There is no pending-settings
//! column to delay the write itself.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use terra_core::domain::{
    AccountId, BusinessCategory, BusinessId, BusinessStatus, OpeningHours, PlotId, PlotStatus,
    PriceLevel,
};
use uuid::Uuid;

use super::econ::Econ;
use super::fail;
use super::host;
use super::model::{
    BizSnap, BusinessOut, FireRequest, HireRequest, HourSnap, OpenRequest, OwnerBlock,
    PatchBusinessRequest, PlotSnap, SeriesPoint, Today,
};
use super::rules;
use super::store::Store;
use crate::error::ApiError;
use crate::state::AppState;

/// Opens a business on an owned plot.
pub(crate) async fn open_business(
    state: &AppState,
    owner: AccountId,
    _idem: Uuid,
    body: OpenRequest,
) -> Result<BusinessOut, ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    let now = host::now(state);
    let out = open_in(&mut store, &econ, owner, &body, now).await?;
    store.commit().await?;
    crate::avatar::publish(state, owner).await;
    tracing::info!(%owner, business_id = %out.business_id, "business opened");
    Ok(out)
}

/// Public fields for any signed-in player. Books and hints for the owner.
pub(crate) async fn get_business(
    state: &AppState,
    viewer: AccountId,
    id: BusinessId,
) -> Result<BusinessOut, ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    let now = host::now(state);
    let biz = store.business(id).await?.ok_or(ApiError::NotFound)?;
    let out = render(&mut store, &econ, &biz, viewer == biz.owner, now, None).await?;
    store.commit().await?;
    Ok(out)
}

/// Changes price, hours, or staff. Staff must cover hired players and the cap.
pub(crate) async fn patch_business(
    state: &AppState,
    owner: AccountId,
    id: BusinessId,
    _idem: Uuid,
    body: PatchBusinessRequest,
) -> Result<BusinessOut, ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    let now = host::now(state);
    let out = patch_in(&mut store, &econ, owner, id, &body, now).await?;
    store.commit().await?;
    crate::avatar::publish(state, owner).await;
    Ok(out)
}

/// Closes the business. A taken-over POI returns to NPC demand because the
/// tick only reads `origin_poi_id` of open businesses.
pub(crate) async fn close_business(
    state: &AppState,
    owner: AccountId,
    id: BusinessId,
    _idem: Uuid,
) -> Result<(), ApiError> {
    let mut store = Store::begin(state).await?;
    let mut biz = load_owned(&mut store, owner, id).await?;
    biz.status = BusinessStatus::Closed;
    store.save_business(&biz).await?;
    store.commit().await?;
    crate::avatar::publish(state, owner).await;
    Ok(())
}

/// Hires a player in the same city. Auto-accepted; the target is notified.
pub(crate) async fn hire(
    state: &AppState,
    owner: AccountId,
    id: BusinessId,
    _idem: Uuid,
    body: HireRequest,
) -> Result<(), ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    hire_in(&mut store, &econ, owner, id, &body).await?;
    store.commit().await?;
    crate::avatar::publish(state, owner).await;
    crate::avatar::publish(state, body.account_id).await;
    Ok(())
}

/// Dismisses an employee and sends them back to an NPC workplace.
pub(crate) async fn fire(
    state: &AppState,
    owner: AccountId,
    id: BusinessId,
    _idem: Uuid,
    body: FireRequest,
) -> Result<(), ApiError> {
    let mut store = Store::begin(state).await?;
    let compiled = host::bundle(state);
    let econ = Econ::new(&compiled);
    let _biz = load_owned(&mut store, owner, id).await?;
    release(&mut store, &econ, id, body.account_id, true).await?;
    store.commit().await?;
    crate::avatar::publish(state, owner).await;
    crate::avatar::publish(state, body.account_id).await;
    Ok(())
}

async fn open_in(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    owner: AccountId,
    body: &OpenRequest,
    now: DateTime<Utc>,
) -> Result<BusinessOut, ApiError> {
    let plot_id = PlotId::new(&body.plot_id).map_err(|_| fail::validation("plot_id"))?;
    let category: BusinessCategory = body
        .category
        .parse()
        .map_err(|_| fail::validation("category"))?;
    let plot = store.plot(&plot_id).await?.ok_or(ApiError::NotFound)?;
    ensure_can_operate(store, econ, owner, &plot).await?;
    if store.open_on_plot(&plot_id).await?.is_some() {
        return Err(ApiError::Conflict);
    }
    rules::validate_name_parts(econ.compiled().bundle(), &body.name_parts, category)?;
    if !rules::zoning_allows(&plot.zoning, plot.landuse.as_deref(), category) {
        return Err(ApiError::Zoning);
    }
    let capacity = econ.customer_capacity(plot.area_m2, category);
    let quality = econ.quality(1.0, capacity, plot.condition)?;
    let origin = takeover_poi(store, &plot_id, category).await?;
    let biz = BizSnap {
        business_id: BusinessId::from_uuid(Uuid::now_v7()),
        plot_id,
        owner,
        city_id: plot.city_id,
        category,
        name_parts: body.name_parts.clone(),
        price_level: PriceLevel::Standard,
        hours: OpeningHours::Day,
        staff: 1,
        quality,
        status: BusinessStatus::Open,
        origin_poi_id: origin,
    };
    store.insert_business(&biz).await?;
    render(store, econ, &biz, true, now, None).await
}

async fn patch_in(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    owner: AccountId,
    id: BusinessId,
    body: &PatchBusinessRequest,
    now: DateTime<Utc>,
) -> Result<BusinessOut, ApiError> {
    let mut biz = load_owned(store, owner, id).await?;
    if let Some(price) = &body.price_level {
        biz.price_level = price.parse().map_err(|_| fail::validation("price_level"))?;
    }
    if let Some(hours) = &body.hours {
        biz.hours = hours.parse().map_err(|_| fail::validation("hours"))?;
    }
    if let Some(staff) = body.staff {
        biz.staff = check_staff(store, econ, &biz, staff).await?;
        let capacity = econ.customer_capacity(plot_area(store, &biz.plot_id).await?, biz.category);
        biz.quality = econ.quality(
            staff_f64(biz.staff),
            capacity,
            plot_condition(store, &biz.plot_id).await?,
        )?;
    }
    store.save_business(&biz).await?;
    let effective = Some(rules::next_tick_start(now)?);
    render(store, econ, &biz, true, now, effective).await
}

async fn hire_in(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    owner: AccountId,
    id: BusinessId,
    body: &HireRequest,
) -> Result<(), ApiError> {
    let biz = load_owned(store, owner, id).await?;
    if body.wage_per_hour < 0 {
        return Err(fail::validation("wage_per_hour"));
    }
    let target = store
        .account(body.account_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if !target.onboarded {
        return Err(ApiError::Forbidden);
    }
    let mut avatar = store
        .avatar(body.account_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if avatar.city_id != biz.city_id {
        return Err(ApiError::NotInCity);
    }
    if avatar.workplace_business_id.is_some() {
        return Err(ApiError::Conflict);
    }
    let hired = i32::try_from(store.employees(id).await?.len()).unwrap_or(i32::MAX);
    // The staff setting may not exceed the cap the floor area allows, and a
    // hire may not either, even when an older setting was above it.
    let area = plot_area(store, &biz.plot_id).await?;
    let cap = econ.staff_cap(area, biz.category).min(biz.staff);
    if hired.saturating_add(1) > cap {
        return Err(fail::validation("staff"));
    }
    let city = store.city(biz.city_id).await?.ok_or(ApiError::NotFound)?;
    let reality = store.reality(&city.country).await?;
    let minimum = Econ::min_wage(&reality, city.wage_index)?;
    if body.wage_per_hour < minimum {
        return Err(fail::validation("wage_per_hour"));
    }
    avatar.workplace_business_id = Some(id);
    avatar.workplace_poi_id = None;
    avatar.wage_override = Some(body.wage_per_hour);
    store.save_avatar(&avatar).await?;
    store
        .notify(
            body.account_id,
            "hired",
            serde_json::json!({
                "business_id": id.to_string(),
                "wage_per_hour": body.wage_per_hour,
            }),
        )
        .await?;
    Ok(())
}

pub(crate) async fn release(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    business_id: BusinessId,
    employee: AccountId,
    notify_fired: bool,
) -> Result<(), ApiError> {
    let mut avatar = store.avatar(employee).await?.ok_or(ApiError::NotFound)?;
    if avatar.workplace_business_id != Some(business_id) {
        return Err(ApiError::Conflict);
    }
    let poi = nearest_npc_job(store, econ, &avatar).await?;
    avatar.workplace_business_id = None;
    avatar.wage_override = None;
    avatar.workplace_poi_id = poi;
    store.save_avatar(&avatar).await?;
    if notify_fired {
        store
            .notify(
                employee,
                "fired",
                serde_json::json!({ "business_id": business_id.to_string() }),
            )
            .await?;
    }
    Ok(())
}

async fn nearest_npc_job(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    avatar: &super::model::AvatarSnap,
) -> Result<Option<terra_core::domain::PoiId>, ApiError> {
    use terra_core::domain::{Workplace, parse_workplace};
    let Some(profession) = econ.profession(&avatar.profession) else {
        return Ok(None);
    };
    let pois = store
        .pois_within(avatar.lon, avatar.lat, rules::SCHOOL_RADIUS_M)
        .await?;
    let mut best: Option<(f64, terra_core::domain::PoiId)> = None;
    for workplace in &profession.workplaces {
        let Ok(kind) = parse_workplace(workplace) else {
            continue;
        };
        let candidate = match kind {
            Workplace::Office => store.nearest_office(avatar.lon, avatar.lat).await?,
            Workplace::Business(category) => pois
                .iter()
                .find(|poi| poi.category == Some(category))
                .map(|poi| poi.poi_id.clone()),
            Workplace::Civic(civic) => pois
                .iter()
                .find(|poi| poi.civic_kind == Some(civic))
                .map(|poi| poi.poi_id.clone()),
        };
        let Some(poi_id) = candidate else {
            continue;
        };
        let Some(poi) = store.poi(&poi_id).await? else {
            continue;
        };
        let distance = rules::distance_m((avatar.lon, avatar.lat), (poi.lon, poi.lat));
        if best.as_ref().is_none_or(|current| distance < current.0) {
            best = Some((distance, poi_id));
        }
    }
    Ok(best.map(|(_, poi)| poi))
}

async fn load_owned(
    store: &mut Store<'_>,
    owner: AccountId,
    id: BusinessId,
) -> Result<BizSnap, ApiError> {
    let biz = store.business(id).await?.ok_or(ApiError::NotFound)?;
    if biz.owner != owner {
        return Err(ApiError::NotOwner);
    }
    let plot = store.plot(&biz.plot_id).await?.ok_or(ApiError::NotFound)?;
    if plot.frozen {
        return Err(ApiError::PlotFrozen);
    }
    // The business belongs to whoever owns the ground: a plot sold from under
    // it leaves the old owner with nothing to manage.
    if plot.owner != Some(owner) {
        return Err(ApiError::NotOwner);
    }
    Ok(biz)
}

async fn ensure_can_operate(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    owner: AccountId,
    plot: &PlotSnap,
) -> Result<(), ApiError> {
    if plot.frozen {
        return Err(ApiError::PlotFrozen);
    }
    if plot.owner != Some(owner) || plot.status != PlotStatus::Owned {
        return Err(ApiError::NotOwner);
    }
    if plot.civic_kind.is_some() || rules::kind_is_public(plot.kind) {
        return Err(ApiError::PublicBuilding);
    }
    if rules::kind_forbids_business(plot.kind) {
        return Err(ApiError::Zoning);
    }
    let avatar = store.avatar(owner).await?.ok_or(ApiError::NotFound)?;
    if avatar.housing == terra_core::domain::Housing::Homeless && !econ.homeless_can_run_business()
    {
        return Err(ApiError::HomelessRestriction);
    }
    Ok(())
}

async fn takeover_poi(
    store: &mut Store<'_>,
    plot: &PlotId,
    category: BusinessCategory,
) -> Result<Option<terra_core::domain::PoiId>, ApiError> {
    let pois = store.pois_on_plot(plot).await?;
    Ok(pois
        .into_iter()
        .find(|poi| poi.category == Some(category))
        .map(|poi| poi.poi_id))
}

async fn check_staff(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    biz: &BizSnap,
    staff: i64,
) -> Result<i32, ApiError> {
    let staff = i32::try_from(staff).map_err(|_| fail::validation("staff"))?;
    if staff < 1 {
        return Err(fail::validation("staff"));
    }
    let area = plot_area(store, &biz.plot_id).await?;
    let cap = econ.staff_cap(area, biz.category);
    if staff > cap {
        return Err(fail::validation("staff"));
    }
    let hired = i32::try_from(store.employees(biz.business_id).await?.len()).unwrap_or(i32::MAX);
    if staff < hired {
        return Err(fail::validation("staff"));
    }
    Ok(staff)
}

#[allow(clippy::cast_precision_loss)]
fn staff_f64(staff: i32) -> f64 {
    f64::from(staff)
}

async fn plot_area(store: &mut Store<'_>, plot: &PlotId) -> Result<f64, ApiError> {
    Ok(store.plot(plot).await?.ok_or(ApiError::NotFound)?.area_m2)
}

async fn plot_condition(store: &mut Store<'_>, plot: &PlotId) -> Result<f64, ApiError> {
    Ok(store.plot(plot).await?.ok_or(ApiError::NotFound)?.condition)
}

async fn render(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    biz: &BizSnap,
    owner: bool,
    now: DateTime<Utc>,
    effective_from: Option<DateTime<Utc>>,
) -> Result<BusinessOut, ApiError> {
    let owner_block = if owner {
        Some(owner_stats(store, econ, biz, now).await?)
    } else {
        None
    };
    Ok(BusinessOut {
        business_id: biz.business_id,
        plot_id: biz.plot_id.clone(),
        category: biz.category,
        name_parts: biz.name_parts.clone(),
        price_level: biz.price_level,
        hours: biz.hours,
        staff: biz.staff,
        quality: biz.quality,
        status: biz.status,
        owner: owner_block,
        effective_from,
    })
}

async fn owner_stats(
    store: &mut Store<'_>,
    econ: &Econ<'_>,
    biz: &BizSnap,
    now: DateTime<Utc>,
) -> Result<OwnerBlock, ApiError> {
    let plot = store.plot(&biz.plot_id).await?.ok_or(ApiError::NotFound)?;
    let today_date = rules::local_date(now, &plot.tz)?;
    let (start, end) = rules::local_day_bounds(today_date, &plot.tz)?;
    let hours = store.hourly(biz.business_id, now).await?;
    let today = sum_today(&hours, start, end)?;
    let series = series_30d(&hours, today_date, &plot.tz)?;
    let capacity = econ.customer_capacity(plot.area_m2, biz.category);
    let hint = econ.hint(staff_f64(biz.staff), capacity)?;
    Ok(OwnerBlock {
        today,
        series_30d: series,
        hint_key: hint.clone(),
        hint_params: hint.map(|_| serde_json::json!({})),
        regulars: store.regulars(biz.business_id).await?,
    })
}

fn sum_today(
    hours: &[HourSnap],
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Result<Today, ApiError> {
    let mut customers = 0_i64;
    let mut revenue = 0_i64;
    let mut costs = 0_i64;
    for row in hours {
        if row.hour < start || row.hour >= end {
            continue;
        }
        customers = customers
            .checked_add(i64::from(row.customers))
            .ok_or_else(|| fail::internal("customer total overflow"))?;
        revenue = revenue
            .checked_add(row.revenue)
            .ok_or_else(|| fail::internal("revenue overflow"))?;
        costs = costs
            .checked_add(row.costs)
            .ok_or_else(|| fail::internal("cost overflow"))?;
    }
    Ok(Today {
        customers,
        revenue,
        costs,
        profit: revenue
            .checked_sub(costs)
            .ok_or_else(|| fail::internal("profit overflow"))?,
    })
}

fn series_30d(
    hours: &[HourSnap],
    today: chrono::NaiveDate,
    tz: &str,
) -> Result<Vec<SeriesPoint>, ApiError> {
    let from = today
        .checked_sub_signed(chrono::TimeDelta::days(29))
        .unwrap_or(today);
    let mut days: BTreeMap<chrono::NaiveDate, (i64, i64)> = BTreeMap::new();
    for row in hours {
        let day = rules::local_date(row.hour, tz)?;
        if day < from || day > today {
            continue;
        }
        let entry = days.entry(day).or_insert((0, 0));
        entry.0 = entry
            .0
            .checked_add(row.revenue)
            .ok_or_else(|| fail::internal("series revenue overflow"))?;
        entry.1 = entry
            .1
            .checked_add(row.costs)
            .ok_or_else(|| fail::internal("series cost overflow"))?;
    }
    Ok(days
        .into_iter()
        .map(|(day, (revenue, costs))| SeriesPoint {
            day,
            revenue,
            costs,
        })
        .collect())
}

/// Business display name for the owner's locale.
pub(crate) fn business_name(econ: &Econ<'_>, locale: &str, biz: &BizSnap) -> String {
    rules::compose_name(
        econ.compiled().bundle(),
        locale,
        &biz.name_parts,
        biz.category,
    )
}
