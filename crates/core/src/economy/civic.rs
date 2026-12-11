//! Council size, lever checks, and the election calendar.
//!
//! [`validate_lever`] returns an error key's phrase: lowercase, no trailing
//! period. Zoning values must be category ids from the bundle.

use chrono::{NaiveDate, TimeDelta};

use serde_json::Value;

use crate::cel::{CompiledBundle, Ctx};
use crate::config::Bundle;
use crate::domain::Lever;

use super::error::EconomyError;
use super::inputs::CityFacts;
use super::util::{finite, floor_to_u32};

/// Dates for one yearly election. All fields are local calendar dates.
///
/// Plan 14 wins: the calendar date of the country is the **closing day** of
/// voting. Voting runs for the `voting_days` before it, candidacy for the
/// `candidacy_days` before voting, and notice for the `notice_days` before
/// candidacy. The election closes at the start of `election_day`, at local
/// hour 00.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElectionDates {
    /// The calendar date: the day voting closes.
    pub election_day: NaiveDate,
    /// First day of the notice phase.
    pub notice_start: NaiveDate,
    /// First day candidates may register.
    pub candidacy_start: NaiveDate,
    /// First day of voting.
    pub voting_start: NaiveDate,
    /// Last full day of voting, inclusive: the day before `election_day`.
    pub voting_end: NaiveDate,
}

/// Council size for a city with `members` player members.
///
/// The expression returns a count. This rounds it to the nearest integer
/// and rejects a non-finite result.
///
/// # Errors
///
/// [`EconomyError`] when the expression fails or the count does not fit.
pub fn council_size(members: f64, bundle: &CompiledBundle) -> Result<u32, EconomyError> {
    let city = CityFacts {
        population: Some(0.0),
        area_km2: 0.0,
        members,
        price_index: 1.0,
        wage_index: 1.0,
        vacancy_rate: 0.0,
        property_tax_rate: 0.0,
        sales_tax_rate: 0.0,
        country: String::new(),
        utc_offset_secs: 0,
    };
    let count = bundle.council_size().eval_f64(&city.to_cel(Ctx::new()))?;
    floor_to_u32(finite(count)?.round())
}

/// Checks a proposed lever value against `cfg`.
///
/// `property_tax_rate` and `sales_tax_rate` are JSON numbers inside the
/// inclusive bounds. `inactivity_n` is an integer. `budget` is an object
/// whose keys are exactly `levers.budget.items` and whose values sum to
/// `levers.budget.sum`. `zoning` is an array of known business category ids.
///
/// # Errors
///
/// [`EconomyError::Invalid`] when the value is the wrong shape or out of range.
pub fn validate_lever(lever: Lever, value: &Value, cfg: &Bundle) -> Result<(), EconomyError> {
    match lever {
        Lever::PropertyTaxRate => number_in(
            value,
            cfg.civic.levers.property_tax_rate.min,
            cfg.civic.levers.property_tax_rate.max,
        ),
        Lever::SalesTaxRate => number_in(
            value,
            cfg.civic.levers.sales_tax_rate.min,
            cfg.civic.levers.sales_tax_rate.max,
        ),
        Lever::InactivityN => inactivity(value, cfg),
        Lever::Budget => budget(value, cfg),
        Lever::Zoning => zoning(value, cfg),
    }
}

/// Election dates for `country` in `year`.
///
/// The calendar entry is the country's month and day, or `default` when
/// the country has no row. That date is the closing day of voting.
///
/// # Errors
///
/// [`EconomyError::Invalid`] when the calendar has no default or the date
/// does not exist.
pub fn election_dates(
    country: &str,
    year: i32,
    cfg: &crate::config::CivicConfig,
) -> Result<ElectionDates, EconomyError> {
    election_dates_for(country, year, &cfg.election)
}

/// [`election_dates`] from the election rules alone.
///
/// # Errors
///
/// See [`election_dates`].
pub fn election_dates_for(
    country: &str,
    year: i32,
    rules: &crate::config::ElectionRules,
) -> Result<ElectionDates, EconomyError> {
    let when = rules
        .calendar
        .get(country)
        .or_else(|| rules.calendar.get("default"))
        .ok_or_else(|| EconomyError::Invalid(String::from("election calendar has no default")))?;
    let election_day = NaiveDate::from_ymd_opt(year, u32::from(when.month), u32::from(when.day))
        .ok_or_else(|| EconomyError::Invalid(String::from("election date does not exist")))?;
    let voting_start = sub_days(election_day, rules.voting_days)?;
    let candidacy_start = sub_days(
        election_day,
        rules
            .voting_days
            .checked_add(rules.candidacy_days)
            .ok_or_else(|| {
                EconomyError::Invalid(String::from("election offset is out of range"))
            })?,
    )?;
    let notice_start = sub_days(candidacy_start, rules.notice_days)?;
    Ok(ElectionDates {
        election_day,
        notice_start,
        candidacy_start,
        voting_start,
        voting_end: sub_days(election_day, 1)?,
    })
}

/// Whole days from `since` to `now` meet `days`. The one residency check for
/// the ballot (api) and the election tally (tick).
#[must_use]
pub fn resident_long_enough(
    since: chrono::DateTime<chrono::Utc>,
    now: chrono::DateTime<chrono::Utc>,
    days: u32,
) -> bool {
    now.signed_duration_since(since).num_days() >= i64::from(days)
}

fn number_in(value: &Value, min: f64, max: f64) -> Result<(), EconomyError> {
    let Some(number) = value.as_f64() else {
        return Err(EconomyError::Invalid(String::from(
            "lever value must be a number",
        )));
    };
    if !number.is_finite() || number < min || number > max {
        return Err(EconomyError::Invalid(String::from(
            "lever value is out of range",
        )));
    }
    Ok(())
}

fn inactivity(value: &Value, cfg: &Bundle) -> Result<(), EconomyError> {
    let Some(number) = value.as_u64() else {
        return Err(EconomyError::Invalid(String::from(
            "inactivity lever must be an integer",
        )));
    };
    let min = u64::from(cfg.civic.levers.inactivity_n.min);
    let max = u64::from(cfg.civic.levers.inactivity_n.max);
    if number < min || number > max {
        return Err(EconomyError::Invalid(String::from(
            "lever value is out of range",
        )));
    }
    Ok(())
}

fn budget(value: &Value, cfg: &Bundle) -> Result<(), EconomyError> {
    let Some(object) = value.as_object() else {
        return Err(EconomyError::Invalid(String::from(
            "budget lever must be an object",
        )));
    };
    let items = &cfg.civic.levers.budget.items;
    if object.len() != items.len() || items.iter().any(|item| !object.contains_key(item)) {
        return Err(EconomyError::Invalid(String::from(
            "budget lever keys do not match the config",
        )));
    }
    let mut sum = 0.0;
    for item in items {
        let Some(share) = object.get(item).and_then(Value::as_f64) else {
            return Err(EconomyError::Invalid(String::from(
                "budget share must be a number",
            )));
        };
        if !share.is_finite() || share < 0.0 {
            return Err(EconomyError::Invalid(String::from(
                "budget share is out of range",
            )));
        }
        sum += share;
    }
    if (sum - cfg.civic.levers.budget.sum).abs() > 1e-6 {
        return Err(EconomyError::Invalid(String::from(
            "budget shares do not sum to the required total",
        )));
    }
    Ok(())
}

fn zoning(value: &Value, cfg: &Bundle) -> Result<(), EconomyError> {
    if cfg.civic.levers.zoning.categories_from != "businesses.categories" {
        return Err(EconomyError::Invalid(String::from(
            "zoning categories_from is not businesses.categories",
        )));
    }
    let Some(list) = value.as_array() else {
        return Err(EconomyError::Invalid(String::from(
            "zoning lever must be an array",
        )));
    };
    let mut seen = Vec::with_capacity(list.len());
    for entry in list {
        let Some(id) = entry.as_str() else {
            return Err(EconomyError::Invalid(String::from(
                "zoning entry must be a category id",
            )));
        };
        if cfg.businesses.categories.get(id).is_none() {
            return Err(EconomyError::Invalid(format!(
                "unknown zoning category {id}"
            )));
        }
        if seen.contains(&id) {
            return Err(EconomyError::Invalid(String::from(
                "zoning category is repeated",
            )));
        }
        seen.push(id);
    }
    Ok(())
}

fn sub_days(date: NaiveDate, days: u32) -> Result<NaiveDate, EconomyError> {
    let delta = TimeDelta::try_days(i64::from(days))
        .ok_or_else(|| EconomyError::Invalid(String::from("election offset is out of range")))?;
    date.checked_sub_signed(delta)
        .ok_or_else(|| EconomyError::Invalid(String::from("election date is out of range")))
}
