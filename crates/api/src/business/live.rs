//! `terra-db` adapter for the business and avatar services.
//!
//! Every call runs inside the caller's [`Tx`], so a failed request rolls back
//! the avatar, ledger, and business writes together.

use std::collections::BTreeMap;
use std::str::FromStr;

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use terra_core::domain::{
    AccountId, BusinessId, BusinessStatus, CityId, CivicKind, Coins, DailySlot, LedgerAccount,
    LedgerKind, PlotId, PlotKind, PlotStatus, PoiId,
};
use terra_core::reality::RealitySnapshot;
use terra_db::api::business as q;
use terra_db::{accounts, avatars, bond, businesses, ledger, notifications, registry};
use terra_db::{cities, reality};
use uuid::Uuid;

use super::fail;
use super::model::{
    AccountSnap, AvatarSnap, BizSnap, Candidate, ChoiceOption, CitySnap, DiaryDay, HourSnap,
    PlotSnap, PoiSnap,
};
use crate::error::ApiError;
use crate::store::Tx;

fn parse<T: FromStr>(text: &str, what: &str) -> Result<T, ApiError> {
    text.parse()
        .map_err(|_| fail::internal(format!("stored {what} is invalid")))
}

fn parse_opt<T: FromStr>(text: Option<&str>, what: &str) -> Result<Option<T>, ApiError> {
    text.map(|value| parse(value, what)).transpose()
}

fn plot_id(text: &str) -> Result<PlotId, ApiError> {
    PlotId::new(text).map_err(|_| fail::internal("stored plot id is invalid"))
}

fn poi_id(text: &str) -> Result<PoiId, ApiError> {
    PoiId::new(text).map_err(|_| fail::internal("stored poi id is invalid"))
}

pub(crate) async fn plot(tx: &mut Tx<'_>, id: &PlotId) -> Result<Option<PlotSnap>, ApiError> {
    let Some(row) = q::plot(tx, id.as_str()).await? else {
        return Ok(None);
    };
    let (Some(city_id), Some(tz)) = (row.city_id, row.tz) else {
        return Ok(None);
    };
    let zoning = zoning_map(row.zoning.as_ref().unwrap_or(&Value::Null))?;
    Ok(Some(PlotSnap {
        plot_id: plot_id(&row.plot_id)?,
        owner: row.owner.map(AccountId::from_uuid),
        status: match row.status.as_deref() {
            Some(text) => parse::<PlotStatus>(text, "plot status")?,
            None => PlotStatus::Npc,
        },
        city_id: CityId::new(city_id),
        kind: parse::<PlotKind>(&row.kind, "plot kind")?,
        area_m2: f64::from(row.area_m2),
        levels: i32::from(row.levels.unwrap_or(1)),
        landuse: row.landuse,
        civic_kind: parse_opt::<CivicKind>(row.civic_kind.as_deref(), "civic kind")?,
        condition: row.condition.map_or(1.0, f64::from),
        frozen: row.frozen.unwrap_or(false),
        lon: row.lon,
        lat: row.lat,
        zoning,
        tz,
    }))
}

pub(crate) async fn account(
    tx: &mut Tx<'_>,
    id: AccountId,
) -> Result<Option<AccountSnap>, ApiError> {
    let Some(row) = accounts::account(tx, id).await? else {
        return Ok(None);
    };
    let balance = ledger::balance(tx, &LedgerAccount::Player(id))
        .await?
        .centi();
    Ok(Some(AccountSnap {
        account_id: id,
        display_name: row.display_name,
        locale: row.locale,
        onboarded: row.onboarded,
        balance,
    }))
}

/// Loads an avatar. `lock` takes the row lock, so a second request for the
/// same avatar waits for the first and then sees its committed state.
pub(crate) async fn avatar_locked(
    tx: &mut Tx<'_>,
    id: AccountId,
    lock: bool,
) -> Result<Option<AvatarSnap>, ApiError> {
    let row = if lock {
        avatars::get_for_update(tx, id).await?
    } else {
        avatars::get(tx, id).await?
    };
    let Some(row) = row else {
        return Ok(None);
    };
    let training = row.training().map_err(fail::internal)?;
    let travel = row.travel().map_err(fail::internal)?;
    Ok(Some(AvatarSnap {
        account_id: row.account_id,
        city_id: row.city_id,
        lon: row.lon,
        lat: row.lat,
        home_plot_id: row.home_plot_id,
        housing: row.housing,
        profession: row.profession,
        seniority: row.seniority,
        hours_worked: row.hours_worked,
        training,
        workplace_poi_id: row.workplace_poi_id,
        workplace_business_id: row.workplace_business_id,
        wage_override: row.wage_override.map(Coins::centi),
        needs: row.needs.0,
        traits: row.traits.0,
        hobbies: row.hobbies,
        daily_budget: row.daily_budget.centi(),
        travel,
        activity: activity_value(&row.activity),
        spent_day: row.spent_day,
        nudges_today: i32::from(row.nudges_today),
        spent_today: row.spent_today.centi(),
    }))
}

pub(crate) async fn avatar(tx: &mut Tx<'_>, id: AccountId) -> Result<Option<AvatarSnap>, ApiError> {
    avatar_locked(tx, id, false).await
}

pub(crate) async fn save_avatar(tx: &mut Tx<'_>, avatar: &AvatarSnap) -> Result<(), ApiError> {
    let training = avatar
        .training
        .as_ref()
        .map(serde_json::to_value)
        .transpose()
        .map_err(fail::internal)?;
    let travel = avatar
        .travel
        .as_ref()
        .map(serde_json::to_value)
        .transpose()
        .map_err(fail::internal)?;
    let save = q::AvatarSave {
        account_id: avatar.account_id.as_uuid(),
        city_id: avatar.city_id.get(),
        lon: avatar.lon,
        lat: avatar.lat,
        housing: avatar.housing.to_string(),
        home_plot_id: avatar
            .home_plot_id
            .as_ref()
            .map(|id| id.as_str().to_owned()),
        needs: serde_json::to_value(avatar.needs).map_err(fail::internal)?,
        profession: avatar.profession.clone(),
        seniority: avatar.seniority.to_string(),
        hours_worked: avatar.hours_worked,
        training,
        workplace_poi_id: avatar
            .workplace_poi_id
            .as_ref()
            .map(|id| id.as_str().to_owned()),
        workplace_business_id: avatar.workplace_business_id.map(BusinessId::as_uuid),
        wage_override: avatar.wage_override,
        traits: serde_json::to_value(&avatar.traits).map_err(fail::internal)?,
        hobbies: avatar.hobbies.iter().map(ToString::to_string).collect(),
        daily_budget: avatar.daily_budget,
        travel,
        activity: avatar
            .activity
            .clone()
            .unwrap_or_else(|| Value::Object(serde_json::Map::new())),
        spent_day: avatar.spent_day,
        spent_today: avatar.spent_today,
        nudges_today: i16::try_from(avatar.nudges_today)
            .map_err(|_| fail::internal("nudge count"))?,
    };
    if q::save_avatar(tx, &save).await? == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(())
}

pub(crate) async fn city(tx: &mut Tx<'_>, id: CityId) -> Result<Option<CitySnap>, ApiError> {
    let Some(row) = registry::city(tx, id).await? else {
        return Ok(None);
    };
    let state = cities::state(tx, id).await?;
    Ok(Some(CitySnap {
        city_id: id,
        name: row.name,
        tz: row.tz,
        lon: row.lon,
        lat: row.lat,
        country: row.country,
        wage_index: state.as_ref().map_or(1.0, |state| state.wage_index),
        zoning: zoning_map(state.as_ref().map_or(&Value::Null, |state| &state.zoning))?,
    }))
}

pub(crate) async fn reality(tx: &mut Tx<'_>, country: &str) -> Result<RealitySnapshot, ApiError> {
    let Some(row) = reality::latest_snapshot(tx, country).await? else {
        return Ok(RealitySnapshot::sample());
    };
    serde_json::from_value(row.data).map_err(|_| fail::internal("reality snapshot"))
}

/// Burns `amount` from the wallet. `idem` is the base key of the request; the
/// leg key is derived from it and `kind`. Returns `false` when that leg was
/// already posted (a replay): nothing moved.
pub(crate) async fn charge(
    tx: &mut Tx<'_>,
    account: AccountId,
    amount: i64,
    idem: Uuid,
    kind: LedgerKind,
    city: CityId,
) -> Result<bool, ApiError> {
    if amount == 0 {
        return Ok(true);
    }
    if amount < 0 {
        return Err(fail::validation("amount"));
    }
    let lines = [
        (LedgerAccount::Player(account), Coins::from_centi(-amount)),
        (LedgerAccount::Burn, Coins::from_centi(amount)),
    ];
    let posted = ledger::post_ex(
        tx,
        kind,
        Some(ledger::derive_key(idem, kind.as_str())),
        None,
        Some(city),
        None,
        &Value::Object(serde_json::Map::new()),
        &lines,
    )
    .await;
    match posted {
        Ok(posted) => Ok(posted.inserted),
        Err(terra_db::DbError::InsufficientFunds) => Err(ApiError::InsufficientFunds {
            needed: Some(amount),
        }),
        Err(err) => Err(ApiError::from(err)),
    }
}

pub(crate) async fn open_on_plot(
    tx: &mut Tx<'_>,
    plot: &PlotId,
) -> Result<Option<BusinessId>, ApiError> {
    Ok(businesses::open_on_plot(tx, plot)
        .await?
        .first()
        .map(|row| row.business_id))
}

pub(crate) async fn insert_business(tx: &mut Tx<'_>, biz: &BizSnap) -> Result<(), ApiError> {
    let parts = serde_json::to_value(&biz.name_parts).map_err(|_| fail::internal("name parts"))?;
    businesses::create(
        tx,
        biz.business_id,
        &biz.plot_id,
        biz.owner,
        biz.city_id,
        biz.category,
        &parts,
        biz.origin_poi_id.as_ref(),
    )
    .await?;
    apply_settings(tx, biz).await
}

pub(crate) async fn business(tx: &mut Tx<'_>, id: BusinessId) -> Result<Option<BizSnap>, ApiError> {
    let row = businesses::get(tx, id).await?;
    row.map(biz_snap).transpose()
}

pub(crate) async fn save_business(tx: &mut Tx<'_>, biz: &BizSnap) -> Result<(), ApiError> {
    apply_settings(tx, biz).await?;
    if biz.status == BusinessStatus::Closed {
        businesses::close(tx, biz.business_id).await?;
    }
    Ok(())
}

pub(crate) async fn hourly(
    tx: &mut Tx<'_>,
    id: BusinessId,
    now: DateTime<Utc>,
) -> Result<Vec<HourSnap>, ApiError> {
    let rows = businesses::series_30d(tx, id, now).await?;
    Ok(rows
        .into_iter()
        .map(|row| HourSnap {
            hour: row.hour,
            customers: row.customers,
            revenue: row.revenue.centi(),
            costs: row.costs.centi(),
        })
        .collect())
}

pub(crate) async fn regulars(tx: &mut Tx<'_>, id: BusinessId) -> Result<i64, ApiError> {
    Ok(businesses::regulars_count(tx, id).await?)
}

pub(crate) async fn employees(tx: &mut Tx<'_>, id: BusinessId) -> Result<Vec<AccountId>, ApiError> {
    let rows = q::employees(tx, id.as_uuid()).await?;
    Ok(rows.into_iter().map(AccountId::from_uuid).collect())
}

fn poi_snap(row: q::PoiSql) -> Result<Option<PoiSnap>, ApiError> {
    // A POI outside every city has no snapshot.
    let Some(city_id) = row.city_id else {
        return Ok(None);
    };
    Ok(Some(PoiSnap {
        poi_id: poi_id(&row.poi_id)?,
        plot_id: row.plot_id.as_deref().map(plot_id).transpose()?,
        name: row.name,
        category: parse_opt(row.category.as_deref(), "category")?,
        civic_kind: parse_opt(row.civic_kind.as_deref(), "civic kind")?,
        lon: row.lon,
        lat: row.lat,
        city_id: CityId::new(city_id),
    }))
}

fn poi_snaps(rows: Vec<q::PoiSql>) -> Result<Vec<PoiSnap>, ApiError> {
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.extend(poi_snap(row)?);
    }
    Ok(out)
}

pub(crate) async fn pois_on_plot(tx: &mut Tx<'_>, plot: &PlotId) -> Result<Vec<PoiSnap>, ApiError> {
    poi_snaps(q::pois_on_plot(tx, plot.as_str()).await?)
}

pub(crate) async fn poi(tx: &mut Tx<'_>, id: &PoiId) -> Result<Option<PoiSnap>, ApiError> {
    if let Some(row) = q::poi(tx, id.as_str()).await? {
        return poi_snap(row);
    }
    let Ok(plot) = PlotId::new(id.as_str()) else {
        return Ok(None);
    };
    let Some(building) = registry::building(tx, &plot).await? else {
        return Ok(None);
    };
    let Some(city_id) = building.city_id else {
        return Ok(None);
    };
    Ok(Some(PoiSnap {
        poi_id: id.clone(),
        plot_id: Some(plot),
        name: building.address,
        category: building.category,
        civic_kind: building.civic_kind,
        lon: building.lon,
        lat: building.lat,
        city_id,
    }))
}

pub(crate) async fn pois_within(
    tx: &mut Tx<'_>,
    lon: f64,
    lat: f64,
    radius_m: f64,
) -> Result<Vec<PoiSnap>, ApiError> {
    poi_snaps(q::pois_within(tx, lon, lat, radius_m).await?)
}

pub(crate) async fn nearest_office(
    tx: &mut Tx<'_>,
    lon: f64,
    lat: f64,
) -> Result<Option<PoiId>, ApiError> {
    let Some(city) = registry::city_at(tx, lon, lat).await? else {
        return Ok(None);
    };
    let office = registry::nearest_office(tx, lon, lat, city.city_id, 0).await?;
    office
        .map(|office| poi_id(office.plot_id.as_str()))
        .transpose()
}

pub(crate) async fn candidates(tx: &mut Tx<'_>, city: CityId) -> Result<Vec<Candidate>, ApiError> {
    let rows = q::city_pois(tx, city.get()).await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(poi) = poi_snap(row)? else {
            continue;
        };
        if poi.city_id != city {
            continue;
        }
        let category = poi
            .category
            .map(|item| item.to_string())
            .or_else(|| poi.civic_kind.map(|item| item.to_string()))
            .unwrap_or_default();
        out.push(Candidate {
            id: poi.poi_id.to_string(),
            kind: String::from("poi"),
            name: poi.name.unwrap_or_default(),
            category,
            lon: poi.lon,
            lat: poi.lat,
            city_id: city,
            visits: 0,
        });
    }
    for (id, category, lon, lat) in q::open_businesses(tx, city.get()).await? {
        out.push(Candidate {
            id: id.to_string(),
            kind: String::from("business"),
            name: String::new(),
            category,
            lon,
            lat,
            city_id: city,
            visits: 0,
        });
    }
    Ok(out)
}

pub(crate) async fn visits(
    tx: &mut Tx<'_>,
    account: AccountId,
    place: &str,
) -> Result<(i32, i16), ApiError> {
    Ok(q::visits(tx, account.as_uuid(), place)
        .await?
        .unwrap_or((0, 0)))
}

pub(crate) async fn places(
    tx: &mut Tx<'_>,
    account: AccountId,
) -> Result<Vec<(String, i32, i16)>, ApiError> {
    Ok(q::places(tx, account.as_uuid()).await?)
}

pub(crate) async fn locate(
    tx: &mut Tx<'_>,
    place: &str,
) -> Result<Option<(String, String, f64, f64)>, ApiError> {
    if let Ok(id) = PoiId::new(place)
        && let Some(found) = poi(tx, &id).await?
    {
        let category = found
            .category
            .map(|item| item.to_string())
            .or_else(|| found.civic_kind.map(|item| item.to_string()))
            .unwrap_or_default();
        return Ok(Some((
            found.name.unwrap_or_default(),
            category,
            found.lon,
            found.lat,
        )));
    }
    if let Ok(id) = place.parse::<BusinessId>()
        && let Some(biz) = business(tx, id).await?
        && let Some(found) = plot(tx, &biz.plot_id).await?
    {
        return Ok(Some((
            String::new(),
            biz.category.to_string(),
            found.lon,
            found.lat,
        )));
    }
    Ok(None)
}

pub(crate) async fn ensure_choice(
    tx: &mut Tx<'_>,
    account: AccountId,
    day: NaiveDate,
    slot: DailySlot,
    options: Vec<ChoiceOption>,
) -> Result<(Vec<ChoiceOption>, Option<String>), ApiError> {
    let value = serde_json::to_value(&options).map_err(|_| fail::internal("choice options"))?;
    let row = bond::get_or_create_choice(tx, account, day, slot, &value).await?;
    let stored =
        serde_json::from_value(row.options).map_err(|_| fail::internal("choice options"))?;
    Ok((stored, row.chosen))
}

pub(crate) async fn choose(
    tx: &mut Tx<'_>,
    account: AccountId,
    day: NaiveDate,
    slot: DailySlot,
    option_id: &str,
) -> Result<(), ApiError> {
    Ok(bond::choose(tx, account, day, slot, option_id).await?)
}

pub(crate) async fn diary(
    tx: &mut Tx<'_>,
    account: AccountId,
    from: NaiveDate,
) -> Result<Vec<DiaryDay>, ApiError> {
    let rows = bond::read_days(tx, account, DIARY_DAYS).await?;
    let mut by_day: BTreeMap<NaiveDate, Vec<(i16, Value)>> = BTreeMap::new();
    for row in rows {
        if row.day >= from {
            by_day.entry(row.day).or_default().push((row.seq, row.fact));
        }
    }
    Ok(by_day
        .into_iter()
        .rev()
        .map(|(day, mut facts)| {
            facts.sort_by_key(|(seq, _)| *seq);
            DiaryDay {
                day,
                facts: facts.into_iter().map(|(_, fact)| fact).collect(),
            }
        })
        .collect())
}

pub(crate) async fn stamps(
    tx: &mut Tx<'_>,
    account: AccountId,
    city: CityId,
) -> Result<Vec<String>, ApiError> {
    Ok(q::stamps(tx, account.as_uuid(), city.get()).await?)
}

pub(crate) async fn friends(
    tx: &mut Tx<'_>,
    account: AccountId,
) -> Result<Vec<(AccountId, String, i16, i32)>, ApiError> {
    let rows = q::friends(tx, account.as_uuid()).await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, level, meets)| (AccountId::from_uuid(id), name, level, meets))
        .collect())
}

pub(crate) async fn diary_fact(
    tx: &mut Tx<'_>,
    account: AccountId,
    day: NaiveDate,
    fact: Value,
) -> Result<(), ApiError> {
    Ok(bond::append_facts(tx, account, day, &[fact]).await?)
}

pub(crate) async fn activate_city(
    tx: &mut Tx<'_>,
    city: CityId,
    defaults: &cities::CityDefaults,
) -> Result<(), ApiError> {
    cities::ensure_state(tx, city, defaults).await?;
    cities::mark_active(tx, city).await?;
    Ok(())
}

pub(crate) async fn notify(
    tx: &mut Tx<'_>,
    account: AccountId,
    kind: &str,
    payload: &Value,
) -> Result<(), ApiError> {
    notifications::create(tx, account, kind, payload).await?;
    Ok(())
}

async fn apply_settings(tx: &mut Tx<'_>, biz: &BizSnap) -> Result<(), ApiError> {
    let settings = businesses::BusinessSettings {
        price_level: biz.price_level,
        hours: biz.hours,
        staff: i16::try_from(biz.staff).map_err(|_| fail::internal("staff"))?,
        quality: quality_f32(biz.quality)?,
        name_parts: serde_json::to_value(&biz.name_parts)
            .map_err(|_| fail::internal("name parts"))?,
        last_hint_day: None,
    };
    businesses::update_settings(tx, biz.business_id, &settings).await?;
    Ok(())
}

fn biz_snap(row: businesses::Business) -> Result<BizSnap, ApiError> {
    let name_parts =
        serde_json::from_value(row.name_parts).map_err(|_| fail::internal("name parts"))?;
    Ok(BizSnap {
        business_id: row.business_id,
        plot_id: row.plot_id,
        owner: row.owner,
        city_id: row.city_id,
        category: row.category,
        name_parts,
        price_level: row.price_level,
        hours: row.hours,
        staff: i32::from(row.staff),
        quality: f64::from(row.quality),
        status: row.status,
        origin_poi_id: row.origin_poi_id,
    })
}

/// Days of diary facts the avatar view reads.
const DIARY_DAYS: i32 = 30;

fn activity_value(value: &Value) -> Option<Value> {
    if value.is_null() || value.as_object().is_some_and(serde_json::Map::is_empty) {
        None
    } else {
        Some(value.clone())
    }
}

fn zoning_map(value: &Value) -> Result<BTreeMap<String, Vec<String>>, ApiError> {
    if value.is_null() {
        return Ok(BTreeMap::new());
    }
    serde_json::from_value(value.clone()).map_err(|_| fail::internal("zoning"))
}

#[allow(clippy::cast_possible_truncation)]
fn quality_f32(quality: f64) -> Result<f32, ApiError> {
    if !quality.is_finite() {
        return Err(fail::internal("quality"));
    }
    Ok(quality as f32)
}
