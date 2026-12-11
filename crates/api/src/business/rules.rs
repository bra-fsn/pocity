//! Pure checks shared by the business and avatar services.
//!
//! Distances are metres. Fares and budgets are centi-coins. Durations are
//! real seconds. The travel speed-up is `travel.speedup`: real seconds of
//! waiting equal unsped travel time divided by that factor.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use terra_core::config::Bundle;
use terra_core::domain::{BusinessCategory, Coins, Familiarity, GameHour, MoneyError, PlotKind};

use super::fail;

/// Customer slots per hour: footprint area times the category rate.
///
/// `businesses.yaml` documents this as `area_m2 * capacity_per_m2_per_hour`.
#[must_use]
pub(crate) fn customer_capacity(area_m2: f64, per_m2_per_hour: f64) -> f64 {
    if area_m2.is_finite() && per_m2_per_hour.is_finite() {
        (area_m2 * per_m2_per_hour).max(0.0)
    } else {
        0.0
    }
}

/// Staff cap is `floor(customer capacity × staff_cap_per_m2)`, at least 1.
#[must_use]
pub(crate) fn staff_cap(customer_capacity: f64, staff_cap_per_m2: f64) -> i32 {
    let raw = customer_capacity * staff_cap_per_m2;
    if !raw.is_finite() || raw < 1.0 {
        return 1;
    }
    if raw >= f64::from(i32::MAX) {
        return i32::MAX;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let cap = raw.floor() as i32;
    cap.max(1)
}

/// Empty zoning allows every category. A land-use key restricts that land use.
#[must_use]
pub(crate) fn zoning_allows(
    zoning: &BTreeMap<String, Vec<String>>,
    landuse: Option<&str>,
    category: BusinessCategory,
) -> bool {
    if zoning.is_empty() {
        return true;
    }
    let Some(landuse) = landuse else {
        return true;
    };
    match zoning.get(landuse) {
        Some(allowed) => allowed.iter().any(|item| item == category.as_str()),
        None => true,
    }
}

/// Residential plots cannot host a business. Mixed plots can.
#[must_use]
pub(crate) fn kind_forbids_business(kind: PlotKind) -> bool {
    kind == PlotKind::Residential
}

/// Civic buildings are public and cannot host a player business.
#[must_use]
pub(crate) fn kind_is_public(kind: PlotKind) -> bool {
    kind == PlotKind::Civic
}

/// `name_parts` must be the business pattern except `category`, which is the
/// request's category. Every id must exist in the `en` word list (ids are
/// shared across locales).
pub(crate) fn validate_name_parts(
    bundle: &Bundle,
    parts: &BTreeMap<String, String>,
    category: BusinessCategory,
) -> Result<(), crate::error::ApiError> {
    let names = &bundle.names;
    let en = names
        .words
        .get("en")
        .ok_or_else(|| fail::internal("names.yaml has no en locale"))?;
    for class in &names.business.pattern {
        if class == "category" {
            if let Some(value) = parts.get(class)
                && value != category.as_str()
            {
                return Err(fail::validation("name_parts"));
            }
            continue;
        }
        let Some(value) = parts.get(class) else {
            return Err(fail::validation("name_parts"));
        };
        let class_words = en
            .get(class)
            .ok_or_else(|| fail::internal(format!("names.yaml has no class {class}")))?;
        if !class_words.contains_key(value) {
            return Err(fail::validation("name_parts"));
        }
    }
    for class in parts.keys() {
        if !names.business.pattern.iter().any(|item| item == class) {
            return Err(fail::validation("name_parts"));
        }
    }
    Ok(())
}

/// Display name from word ids, for example `Sunny Bear Café`.
pub(crate) fn compose_name(
    bundle: &Bundle,
    locale: &str,
    parts: &BTreeMap<String, String>,
    category: BusinessCategory,
) -> String {
    let names = &bundle.names;
    let mut words = Vec::with_capacity(names.business.pattern.len());
    for class in &names.business.pattern {
        let id = if class == "category" {
            category.as_str()
        } else {
            parts.get(class).map_or("", String::as_str)
        };
        if id.is_empty() {
            continue;
        }
        words.push(display_word(bundle, locale, class, id));
    }
    words.join(" ")
}

fn display_word(bundle: &Bundle, locale: &str, class: &str, id: &str) -> String {
    let from = |locale: &str| {
        bundle
            .names
            .words
            .get(locale)
            .and_then(|classes| classes.get(class))
            .and_then(|words| words.get(id))
            .cloned()
    };
    from(locale)
        .or_else(|| from("en"))
        .unwrap_or_else(|| id.to_owned())
}

/// Maximum `daily_budget` in centi-coins: `max_share × hourly × 8`.
pub(crate) fn max_daily_budget(hourly_centi: i64, max_share: f64) -> Result<i64, MoneyError> {
    if hourly_centi < 0 || !max_share.is_finite() || max_share < 0.0 {
        return Err(MoneyError::NonFinite);
    }
    let day = Coins::from_centi(hourly_centi).checked_mul_f64(8.0)?;
    Ok(day.checked_mul_f64(max_share)?.centi())
}

/// Haversine distance in metres. Coordinates are degrees, longitude first.
#[must_use]
pub(crate) fn distance_m(from: (f64, f64), to: (f64, f64)) -> f64 {
    const EARTH_M: f64 = 6_371_008.8;
    let (lon1, lat1) = from;
    let (lon2, lat2) = to;
    if ![lon1, lat1, lon2, lat2]
        .iter()
        .all(|value| value.is_finite())
    {
        return f64::MAX;
    }
    let phi1 = lat1.to_radians();
    let phi2 = lat2.to_radians();
    let d_phi = (lat2 - lat1).to_radians();
    let d_lambda = (lon2 - lon1).to_radians();
    let h = (d_phi / 2.0).sin().powi(2) + phi1.cos() * phi2.cos() * (d_lambda / 2.0).sin().powi(2);
    let c = 2.0 * h.sqrt().clamp(0.0, 1.0).asin();
    EARTH_M * c
}

/// Walking time at `kmh`, at least 15 minutes.
#[must_use]
pub(crate) fn walk_seconds(distance_m: f64, kmh: f64) -> i64 {
    const MIN_S: i64 = 15 * 60;
    if !distance_m.is_finite() || !kmh.is_finite() || kmh <= 0.0 || distance_m <= 0.0 {
        return MIN_S;
    }
    let seconds = distance_m / 1000.0 / kmh * 3600.0;
    nearest_i64(seconds).unwrap_or(MIN_S).max(MIN_S)
}

/// One offered mode. `duration_s` is real waiting time after the speed-up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TravelOffer {
    /// `walk`, `bus`, `train`, or `flight`.
    pub mode: terra_core::domain::TravelMode,
    /// Centi-coins, burned on booking.
    pub fare: i64,
    /// Real seconds until arrival.
    pub duration_s: i64,
}

/// Quotes from `travel.yaml`. Flight is omitted under `min_km`.
pub(crate) fn travel_offers(
    bundle: &Bundle,
    from: (f64, f64),
    to: (f64, f64),
) -> Result<Vec<TravelOffer>, crate::error::ApiError> {
    let travel = &bundle.travel;
    let metres = distance_m(from, to);
    let km = metres / 1000.0;
    let mut offers = Vec::with_capacity(4);
    for mode in terra_core::domain::TravelMode::ALL {
        let cfg = travel.modes.get(*mode);
        if cfg.min_km.is_some_and(|min| km < min) {
            continue;
        }
        let fare_coins = cfg.fare_base + cfg.fare_per_km * km;
        let fare = Coins::from_coins_f64(fare_coins)
            .map_err(|_| fail::internal("travel fare is not finite"))?
            .centi();
        let duration_s = travel_duration_s(metres, cfg.kmh, travel.speedup);
        offers.push(TravelOffer {
            mode: *mode,
            fare,
            duration_s,
        });
    }
    Ok(offers)
}

/// Real seconds for a trip of `metres` at `kmh`, after dividing by `speedup`.
#[must_use]
pub(crate) fn travel_duration_s(metres: f64, kmh: f64, speedup: f64) -> i64 {
    if !metres.is_finite() || !kmh.is_finite() || !speedup.is_finite() {
        return 0;
    }
    if metres <= 0.0 || kmh <= 0.0 || speedup <= 0.0 {
        return 0;
    }
    let real_s = metres / 1000.0 / kmh * 3600.0 / speedup;
    nearest_i64(real_s).unwrap_or(0).max(0)
}

fn nearest_i64(value: f64) -> Option<i64> {
    if !value.is_finite() || value >= 9_007_199_254_740_992.0 || value <= -9_007_199_254_740_992.0 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(value.round() as i64)
}

/// Local calendar date in an IANA zone.
pub(crate) fn local_date(
    now: DateTime<Utc>,
    tz_name: &str,
) -> Result<NaiveDate, crate::error::ApiError> {
    let tz: Tz = tz_name
        .parse()
        .map_err(|_| fail::internal(format!("unknown time zone {tz_name}")))?;
    Ok(now.with_timezone(&tz).date_naive())
}

/// UTC interval `[start, end)` of a local calendar day.
pub(crate) fn local_day_bounds(
    day: NaiveDate,
    tz_name: &str,
) -> Result<(DateTime<Utc>, DateTime<Utc>), crate::error::ApiError> {
    let tz: Tz = tz_name
        .parse()
        .map_err(|_| fail::internal(format!("unknown time zone {tz_name}")))?;
    let start = local_midnight(day, tz)?;
    let next = day
        .succ_opt()
        .ok_or_else(|| fail::internal("local day overflow"))?;
    let end = local_midnight(next, tz)?;
    Ok((start, end))
}

fn local_midnight(day: NaiveDate, tz: Tz) -> Result<DateTime<Utc>, crate::error::ApiError> {
    use chrono::LocalResult;
    let midnight = day
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| fail::internal("local midnight"))?;
    match tz.from_local_datetime(&midnight) {
        LocalResult::Single(local) | LocalResult::Ambiguous(local, _) => {
            Ok(local.with_timezone(&Utc))
        }
        LocalResult::None => Err(fail::internal("local midnight does not exist")),
    }
}

/// Start of the next game hour. Settings apply from this instant.
pub(crate) fn next_tick_start(now: DateTime<Utc>) -> Result<DateTime<Utc>, crate::error::ApiError> {
    GameHour::containing(now)
        .next()
        .map(GameHour::start)
        .ok_or_else(|| fail::internal("next tick hour is out of range"))
}

/// Visit count to a familiarity name.
#[must_use]
pub(crate) fn familiarity_of(visits: i32, known: u32, regular: u32, favourite: u32) -> Familiarity {
    let visits = u32::try_from(visits).unwrap_or(0);
    if visits >= favourite {
        Familiarity::Favourite
    } else if visits >= regular {
        Familiarity::Regular
    } else if visits >= known {
        Familiarity::Known
    } else {
        Familiarity::New
    }
}

/// Move `weight` toward 1 by `step`, staying in 0..=1.
#[must_use]
pub(crate) fn nudge_trait(weight: f32, step: f64) -> f32 {
    if !step.is_finite() || step <= 0.0 {
        return weight.clamp(0.0, 1.0);
    }
    let step = f32_from_f64(step);
    (weight + step).clamp(0.0, 1.0)
}

fn f32_from_f64(value: f64) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    #[allow(clippy::cast_possible_truncation)]
    let narrowed = value as f32;
    if narrowed.is_finite() { narrowed } else { 0.0 }
}

/// How far a school search looks, in metres.
///
/// No config key names this radius. 100 km covers a city's schools without
/// scanning the planet.
pub(crate) const SCHOOL_RADIUS_M: f64 = 100_000.0;

#[cfg(test)]
mod tests {
    use super::*;
    use terra_core::cel::CompiledBundle;
    use terra_core::domain::TravelMode;

    #[test]
    fn staff_cap_is_capacity_times_density_at_least_one() {
        assert_eq!(staff_cap(16.8, 0.02), 1);
        assert_eq!(staff_cap(280.0, 0.02), 5);
        assert_eq!(staff_cap(0.0, 0.02), 1);
    }

    #[test]
    fn zoning_empty_allows_and_a_listed_landuse_restricts() {
        let mut zoning = BTreeMap::new();
        assert!(zoning_allows(
            &zoning,
            Some("retail"),
            BusinessCategory::Cafe
        ));
        zoning.insert(String::from("retail"), vec![String::from("restaurant")]);
        assert!(!zoning_allows(
            &zoning,
            Some("retail"),
            BusinessCategory::Cafe
        ));
        assert!(zoning_allows(
            &zoning,
            Some("commercial"),
            BusinessCategory::Cafe
        ));
        assert!(kind_forbids_business(PlotKind::Residential));
        assert!(!kind_forbids_business(PlotKind::Mixed));
        assert!(kind_is_public(PlotKind::Civic));
    }

    #[test]
    fn names_accept_sunny_bear_and_reject_free_text() {
        let bundle = load().bundle().clone();
        let mut parts = BTreeMap::new();
        parts.insert(String::from("adj"), String::from("sunny"));
        parts.insert(String::from("noun"), String::from("bear"));
        assert!(validate_name_parts(&bundle, &parts, BusinessCategory::Cafe).is_ok());
        assert_eq!(
            compose_name(&bundle, "en", &parts, BusinessCategory::Cafe),
            "Sunny Bear Café"
        );
        parts.insert(String::from("noun"), String::from("drop table"));
        assert!(validate_name_parts(&bundle, &parts, BusinessCategory::Cafe).is_err());
    }

    #[test]
    fn budget_walk_and_traits_follow_the_config_rules() {
        assert_eq!(max_daily_budget(1_000, 0.5).expect("budget"), 4_000);
        assert_eq!(walk_seconds(0.0, 5.0), 900);
        assert_eq!(walk_seconds(5_000.0, 5.0), 3_600);
        assert_eq!(walk_seconds(100.0, 5.0), 900);
        assert!((nudge_trait(0.9, 0.05) - 0.95).abs() < 1e-5);
        assert!((nudge_trait(0.98, 0.05) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn train_duration_divides_by_the_speedup() {
        let bundle = load();
        let from = (19.040_235, 47.497_912);
        let to = (18.910_6, 47.614_2);
        let offers = travel_offers(bundle.bundle(), from, to).expect("quotes");
        assert!(offers.iter().all(|offer| offer.mode != TravelMode::Flight));
        let train = offers
            .iter()
            .find(|offer| offer.mode == TravelMode::Train)
            .expect("train");
        let metres = distance_m(from, to);
        let unsped = metres / 1000.0 / 120.0 * 3600.0;
        let sped = unsped / bundle.bundle().travel.speedup;
        assert!((f64::from_i64_saturating(train.duration_s) - sped).abs() < 1.0);
        assert!(train.fare > 0);
    }

    #[test]
    fn budapest_local_day_starts_before_utc_midnight_in_winter() {
        let now = DateTime::parse_from_rfc3339("2026-01-15T22:30:00Z")
            .expect("timestamp")
            .with_timezone(&Utc);
        let day = local_date(now, "Europe/Budapest").expect("day");
        assert_eq!(day.to_string(), "2026-01-15");
        let (start, end) = local_day_bounds(day, "Europe/Budapest").expect("bounds");
        assert!(start < now && now < end);
        let next = next_tick_start(now).expect("hour");
        assert_eq!(next.to_rfc3339(), "2026-01-15T23:00:00+00:00");
    }

    fn load() -> CompiledBundle {
        let bundle = Bundle::load_dir("/home/bra/cvs/pocity/config").expect("config");
        CompiledBundle::compile(&bundle).expect("compile")
    }

    trait FromI64Saturating {
        fn from_i64_saturating(value: i64) -> f64;
    }

    impl FromI64Saturating for f64 {
        fn from_i64_saturating(value: i64) -> f64 {
            #[allow(clippy::cast_precision_loss)]
            let widened = value as f64;
            widened
        }
    }
}
