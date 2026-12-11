//! Cross-references that the type system cannot see.

use std::collections::BTreeSet;
use std::str::FromStr;

use crate::domain::{BusinessCategory, CivicKind, parse_workplace};

use super::bundle::Bundle;
use super::error::ConfigError;

const COICOP: &[&str] = &[
    "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12",
];

impl Bundle {
    pub(crate) fn check_refs(&self) -> Result<(), ConfigError> {
        let mut problems = Vec::new();
        self.check_economy(&mut problems);
        self.check_professions(&mut problems);
        self.check_businesses(&mut problems);
        self.check_hazards(&mut problems);
        self.check_names(&mut problems);
        self.check_places(&mut problems);
        self.check_civic(&mut problems);
        self.check_hours(&mut problems);
        if problems.is_empty() {
            Ok(())
        } else {
            Err(ConfigError::Invalid(problems.join("; ")))
        }
    }

    fn check_economy(&self, problems: &mut Vec<String>) {
        let total = self.economy.npc_owner_shares.total();
        if !total.is_finite() || (total - 1.0).abs() > 1e-6 {
            problems.push(format!(
                "economy.npc_owner_shares must sum to 1 (got {total})"
            ));
        }
        for share in [
            self.economy.npc_owner_shares.resident,
            self.economy.npc_owner_shares.company,
            self.economy.npc_owner_shares.municipality,
        ] {
            if !share.is_finite() || share < 0.0 {
                problems.push(String::from("economy.npc_owner_shares must be >= 0"));
                break;
            }
        }
        if self.economy.styles.is_empty() {
            problems.push(String::from("economy.styles must not be empty"));
        }
    }

    fn check_professions(&self, problems: &mut Vec<String>) {
        let mut seen = BTreeSet::new();
        for profession in &self.professions.list {
            if !seen.insert(profession.id.as_str()) {
                problems.push(format!("duplicate profession {}", profession.id));
            }
            if profession.workplaces.is_empty() {
                problems.push(format!("profession {} has no workplaces", profession.id));
            }
            for workplace in &profession.workplaces {
                if parse_workplace(workplace).is_err() {
                    problems.push(format!(
                        "profession {} workplace {workplace} is not a category, civic kind, or office",
                        profession.id
                    ));
                }
            }
            if profession
                .major
                .parse::<u8>()
                .ok()
                .as_ref()
                .is_none_or(|n| !(1..=9).contains(n))
            {
                problems.push(format!(
                    "profession {} major must be an ISCO group 1-9",
                    profession.id
                ));
            }
            if profession.training_days == 0 {
                problems.push(format!(
                    "profession {} training_days must be > 0",
                    profession.id
                ));
            }
        }
        let fallback = &self.businesses.staff_wage_profession_fallback;
        if !seen.contains(fallback.as_str()) {
            problems.push(format!(
                "staff_wage_profession_fallback {fallback} is not a profession"
            ));
        }
    }

    fn check_businesses(&self, problems: &mut Vec<String>) {
        for id in super::businesses::Categories::ids() {
            let Some(category) = self.businesses.categories.get(id) else {
                continue;
            };
            if !COICOP.contains(&category.coicop.as_str()) {
                problems.push(format!(
                    "category {id} coicop {} is not 01-12",
                    category.coicop
                ));
            }
            let Some(shares) = self.businesses.share_of_coicop.get(id) else {
                problems.push(format!("share_of_coicop missing {id}"));
                continue;
            };
            if !shares.contains_key(&category.coicop) {
                problems.push(format!(
                    "category {id} coicop {} is missing from share_of_coicop",
                    category.coicop
                ));
            }
            for (code, share) in shares {
                if !COICOP.contains(&code.as_str()) {
                    problems.push(format!(
                        "share_of_coicop.{id}.{code} is not a COICOP division"
                    ));
                }
                if !share.is_finite() || !(0.0..=1.0).contains(share) {
                    problems.push(format!("share_of_coicop.{id}.{code} must be in 0..=1"));
                }
            }
            if category.osm.is_empty() || category.omt.is_empty() {
                problems.push(format!("category {id} needs osm tags and omt patterns"));
            }
        }
        for (category, trait_name) in &self.bond.trait_affinity {
            if self.businesses.categories.get(category).is_none() {
                problems.push(format!(
                    "trait_affinity.{category} is not a category ({trait_name})"
                ));
            }
        }
    }

    fn check_hazards(&self, problems: &mut Vec<String>) {
        for kind in crate::domain::HazardKind::ALL {
            let radius = self.hazards.radius_km.get(*kind);
            if !radius.is_finite() || radius < 0.0 {
                problems.push(format!("hazards.radius_km.{kind} must be >= 0"));
            }
        }
    }

    fn check_names(&self, problems: &mut Vec<String>) {
        if self.names.words.is_empty() {
            problems.push(String::from("names.words must contain a locale"));
        }
        let patterns = [
            ("display", &self.names.display.pattern),
            ("business", &self.names.business.pattern),
        ];
        for (locale, classes) in &self.names.words {
            for (which, pattern) in patterns {
                if pattern.is_empty() {
                    problems.push(format!("names.{which}.pattern must not be empty"));
                }
                for class in pattern {
                    match classes.get(class) {
                        None => {
                            problems.push(format!("names.words.{locale} missing class {class}"));
                        }
                        Some(words) if words.is_empty() => {
                            problems.push(format!("names.words.{locale}.{class} is empty"));
                        }
                        Some(words) if class == "category" => {
                            for id in super::businesses::Categories::ids() {
                                if !words.contains_key(*id) {
                                    problems.push(format!(
                                        "names.words.{locale}.category missing {id}"
                                    ));
                                }
                            }
                        }
                        Some(_) => {}
                    }
                }
            }
        }
    }

    fn check_places(&self, problems: &mut Vec<String>) {
        for stamp in &self.bond.passport.stamps {
            if !known_place(stamp) {
                problems.push(format!("passport stamp {stamp} is not a known place"));
            }
        }
        for hobby in crate::domain::Hobby::ALL {
            for place in self.routine.hobby_places.get(*hobby) {
                if !known_place(place) {
                    problems.push(format!("hobby_places.{hobby} place {place} is unknown"));
                }
            }
        }
    }

    fn check_civic(&self, problems: &mut Vec<String>) {
        if !self.civic.election.calendar.contains_key("default") {
            problems.push(String::from("civic.election.calendar needs a default date"));
        }
        for (country, date) in &self.civic.election.calendar {
            if !(1..=12).contains(&date.month) || !(1..=31).contains(&date.day) {
                problems.push(format!("election date {country} is not a month and day"));
            }
        }
        if self.civic.levers.zoning.categories_from != "businesses.categories" {
            problems.push(String::from(
                "civic.levers.zoning.categories_from must be businesses.categories",
            ));
        }
        let inactivity = &self.civic.levers.inactivity_n;
        if inactivity.min > inactivity.default || inactivity.default > inactivity.max {
            problems.push(String::from(
                "inactivity_n default must sit between min and max",
            ));
        }
        if !self.routine.holidays.contains_key("default") {
            problems.push(String::from("routine.holidays needs a default list"));
        }
        for (country, dates) in &self.routine.holidays {
            for date in dates {
                if !valid_month_day(date) {
                    problems.push(format!("holiday {country} {date} must be MM-DD"));
                }
            }
        }
    }

    fn check_hours(&self, problems: &mut Vec<String>) {
        let windows = [
            ("day", self.businesses.hours.day),
            ("evening", self.businesses.hours.evening),
            ("late", self.businesses.hours.late),
        ];
        for (name, window) in windows {
            if !window.is_clock_hour() {
                problems.push(format!("businesses.hours.{name} must be within 0..=23"));
            }
        }
        if !self.needs.sleep.hours.is_clock_hour() {
            problems.push(String::from("needs.sleep.hours must be within 0..=23"));
        }
        if self.professions.work_hours.start > 23 || self.professions.work_hours.end > 23 {
            problems.push(String::from("professions.work_hours must be within 0..=23"));
        }
        for day in &self.professions.work_hours.days {
            if !(1..=7).contains(day) {
                problems.push(format!("professions.work_hours day {day} must be 1..=7"));
            }
        }
        for (label, blocks) in [
            ("weekday", &self.routine.weekday),
            ("weekend", &self.routine.weekend),
        ] {
            for block in blocks {
                if block.from > 23 {
                    problems.push(format!("routine.{label} hour {} is past 23", block.from));
                }
            }
        }
        if self.bond.choices.morning_hour > 23 || self.bond.choices.evening_hour > 23 {
            problems.push(String::from("bond.choices hours must be within 0..=23"));
        }
    }
}

fn known_place(name: &str) -> bool {
    BusinessCategory::from_str(name).is_ok()
        || CivicKind::from_str(name).is_ok()
        || name == "park"
        || name == "viewpoint"
}

fn valid_month_day(value: &str) -> bool {
    let Some((month, day)) = value.split_once('-') else {
        return false;
    };
    if month.len() != 2 || day.len() != 2 {
        return false;
    }
    let Ok(month) = month.parse::<u8>() else {
        return false;
    };
    let Ok(day) = day.parse::<u8>() else {
        return false;
    };
    (1..=12).contains(&month) && (1..=31).contains(&day)
}
