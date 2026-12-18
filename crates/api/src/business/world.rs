//! In-memory game rows for tests.
//!
//! Compiled only for unit tests. Production uses `terra-db`.
//! Mutations sit on a draft until [`super::store::Store::commit`].

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde_json::Value;
use terra_core::domain::{
    AccountId, BusinessId, CityId, CivicKind, DailySlot, Housing, PlotId, PlotKind, PlotStatus,
    PoiId,
};
use terra_core::reality::RealitySnapshot;
use uuid::Uuid;

use super::model::{
    AccountSnap, AvatarSnap, BizSnap, Candidate, ChoiceOption, CitySnap, DiaryDay, HourSnap,
    PlotSnap, PoiSnap,
};
use super::rules;

/// One fired notification.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Note {
    /// Recipient.
    pub account_id: AccountId,
    /// Kind, for example `hired`.
    pub kind: String,
    /// Payload.
    pub payload: Value,
}

/// A building plus its holding, if a player owns it.
#[derive(Debug, Clone)]
struct BuildingRow {
    city_id: CityId,
    kind: PlotKind,
    area_m2: f64,
    levels: i32,
    landuse: Option<String>,
    civic_kind: Option<CivicKind>,
    lon: f64,
    lat: f64,
    holding: Option<HoldingRow>,
}

#[derive(Debug, Clone)]
struct HoldingRow {
    owner: AccountId,
    status: PlotStatus,
    condition: f64,
    frozen: bool,
}

#[derive(Debug, Clone)]
struct CityRow {
    name: String,
    tz: String,
    lon: f64,
    lat: f64,
    country: String,
    wage_index: f64,
    zoning: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone)]
struct FamiliarRow {
    visits: i32,
    level: i16,
}

#[derive(Debug, Clone)]
struct ChoiceRow {
    options: Vec<ChoiceOption>,
    chosen: Option<String>,
}

#[derive(Debug, Clone)]
struct FactRow {
    day: NaiveDate,
    seq: i16,
    fact: Value,
}

#[derive(Debug, Clone)]
struct StampRow {
    city_id: CityId,
    stamp: String,
}

#[derive(Debug, Clone)]
struct FriendRow {
    a: AccountId,
    b: AccountId,
    meets: i32,
    level: i16,
}

/// The stand-in database.
#[derive(Debug, Clone, Default)]
pub(crate) struct World {
    accounts: BTreeMap<AccountId, AccountSnap>,
    avatars: BTreeMap<AccountId, AvatarSnap>,
    cities: BTreeMap<CityId, CityRow>,
    buildings: BTreeMap<PlotId, BuildingRow>,
    pois: BTreeMap<PoiId, PoiSnap>,
    businesses: BTreeMap<BusinessId, BizSnap>,
    hourly: Vec<(BusinessId, HourSnap)>,
    familiar: BTreeMap<(AccountId, String), FamiliarRow>,
    choices: BTreeMap<(AccountId, NaiveDate, DailySlot), ChoiceRow>,
    diary: BTreeMap<AccountId, Vec<FactRow>>,
    stamps: Vec<(AccountId, StampRow)>,
    friends: Vec<FriendRow>,
    notes: Vec<Note>,
    ledger: BTreeMap<Uuid, i64>,
}

#[allow(dead_code)] // builders for fixtures that later tests use
impl World {
    /// Empty world.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Insert a city. Zoning starts empty, which allows every category.
    pub(crate) fn city(
        &mut self,
        id: CityId,
        name: &str,
        tz: &str,
        lon: f64,
        lat: f64,
    ) -> &mut Self {
        self.cities.insert(
            id,
            CityRow {
                name: name.to_owned(),
                tz: tz.to_owned(),
                lon,
                lat,
                country: String::from("HU"),
                wage_index: 1.0,
                zoning: BTreeMap::new(),
            },
        );
        self
    }

    /// Restrict `landuse` in `city` to `categories`.
    pub(crate) fn zone(&mut self, city: CityId, landuse: &str, categories: &[&str]) {
        if let Some(row) = self.cities.get_mut(&city) {
            row.zoning.insert(
                landuse.to_owned(),
                categories.iter().map(|item| (*item).to_owned()).collect(),
            );
        }
    }

    /// Account plus avatar. Returns the new account id.
    #[allow(clippy::too_many_arguments)] // mirrors the SQL column list
    pub(crate) fn spawn(
        &mut self,
        locale: &str,
        housing: Housing,
        profession: &str,
        balance: i64,
        city: CityId,
        lon: f64,
        lat: f64,
    ) -> AccountId {
        let account_id = AccountId::from_uuid(Uuid::now_v7());
        self.accounts.insert(
            account_id,
            AccountSnap {
                account_id,
                display_name: String::from("Sunny Bear"),
                locale: locale.to_owned(),
                onboarded: true,
                balance,
            },
        );
        self.avatars.insert(
            account_id,
            AvatarSnap {
                account_id,
                city_id: city,
                lon,
                lat,
                home_plot_id: None,
                housing,
                profession: profession.to_owned(),
                seniority: terra_core::domain::Seniority::Junior,
                hours_worked: 0,
                training: None,
                workplace_poi_id: None,
                workplace_business_id: None,
                wage_override: None,
                needs: terra_core::domain::Needs {
                    food: 80.0,
                    rest: 80.0,
                    fun: 80.0,
                },
                traits: terra_core::domain::Traits::default(),
                hobbies: Vec::new(),
                daily_budget: 0,
                travel: None,
                activity: None,
                spent_day: None,
                nudges_today: 0,
                spent_today: 0,
            },
        );
        account_id
    }

    #[allow(clippy::too_many_arguments)] // mirrors the SQL column list
    /// Owned plot with a registry building.
    pub(crate) fn plot(
        &mut self,
        owner: AccountId,
        plot_id: &str,
        city: CityId,
        kind: PlotKind,
        area_m2: f64,
        lon: f64,
        lat: f64,
        frozen: bool,
    ) -> PlotId {
        let plot_id = PlotId::new(plot_id).expect("plot id");
        self.buildings.insert(
            plot_id.clone(),
            BuildingRow {
                city_id: city,
                kind,
                area_m2,
                levels: 1,
                landuse: Some(String::from("retail")),
                civic_kind: None,
                lon,
                lat,
                holding: Some(HoldingRow {
                    owner,
                    status: PlotStatus::Owned,
                    condition: 1.0,
                    frozen,
                }),
            },
        );
        plot_id
    }

    /// Hand a plot to another owner without touching its businesses.
    pub(crate) fn set_plot_owner(&mut self, plot_id: &PlotId, owner: AccountId) {
        if let Some(holding) = self
            .buildings
            .get_mut(plot_id)
            .and_then(|row| row.holding.as_mut())
        {
            holding.owner = owner;
        }
    }

    /// Mark a building as civic.
    pub(crate) fn make_civic(&mut self, plot_id: &PlotId, kind: CivicKind) {
        if let Some(row) = self.buildings.get_mut(plot_id) {
            row.kind = PlotKind::Civic;
            row.civic_kind = Some(kind);
        }
    }

    #[allow(clippy::too_many_arguments)] // mirrors the SQL column list
    /// Registry POI.
    pub(crate) fn poi(
        &mut self,
        poi_id: &str,
        plot_id: Option<&PlotId>,
        name: &str,
        category: Option<&str>,
        civic: Option<CivicKind>,
        lon: f64,
        lat: f64,
        city: CityId,
    ) -> PoiId {
        let poi_id = PoiId::new(poi_id).expect("poi id");
        let category = category.and_then(|value| value.parse().ok());
        self.pois.insert(
            poi_id.clone(),
            PoiSnap {
                poi_id: poi_id.clone(),
                plot_id: plot_id.cloned(),
                name: Some(name.to_owned()),
                category,
                civic_kind: civic,
                lon,
                lat,
                city_id: city,
            },
        );
        poi_id
    }

    /// Set the avatar's home and NPC workplace.
    pub(crate) fn settle(&mut self, account: AccountId, home: &PlotId, workplace: &PoiId) {
        if let Some(avatar) = self.avatars.get_mut(&account) {
            avatar.home_plot_id = Some(home.clone());
            avatar.workplace_poi_id = Some(workplace.clone());
        }
    }

    /// Familiarity row. `level` is 0..=3.
    pub(crate) fn familiar(&mut self, account: AccountId, place: &str, visits: i32, level: i16) {
        self.familiar
            .insert((account, place.to_owned()), FamiliarRow { visits, level });
    }

    /// Diary fact.
    pub(crate) fn fact(&mut self, account: AccountId, day: NaiveDate, fact: Value) {
        let rows = self.diary.entry(account).or_default();
        let seq = i16::try_from(rows.len()).unwrap_or(i16::MAX);
        rows.push(FactRow { day, seq, fact });
    }

    /// Passport stamp.
    pub(crate) fn stamp(&mut self, account: AccountId, city: CityId, stamp: &str) {
        self.stamps.push((
            account,
            StampRow {
                city_id: city,
                stamp: stamp.to_owned(),
            },
        ));
    }

    /// Friendship. `a` and `b` are ordered by the caller or here.
    pub(crate) fn friend(&mut self, one: AccountId, two: AccountId, meets: i32, level: i16) {
        let (a, b) = if one <= two { (one, two) } else { (two, one) };
        self.friends.push(FriendRow { a, b, meets, level });
    }

    /// Rename an account. Tests use this for friend display names.
    pub(crate) fn rename(&mut self, account: AccountId, name: &str) {
        if let Some(row) = self.accounts.get_mut(&account) {
            row.display_name = name.to_owned();
        }
    }

    pub(crate) fn plot_snap(&self, id: &PlotId) -> Option<PlotSnap> {
        let building = self.buildings.get(id)?;
        let city = self.cities.get(&building.city_id)?;
        let holding = building.holding.as_ref();
        Some(PlotSnap {
            plot_id: id.clone(),
            owner: holding.map(|row| row.owner),
            status: holding.map_or(PlotStatus::Npc, |row| row.status),
            city_id: building.city_id,
            kind: building.kind,
            area_m2: building.area_m2,
            levels: building.levels,
            landuse: building.landuse.clone(),
            civic_kind: building.civic_kind,
            condition: holding.map_or(1.0, |row| row.condition),
            frozen: holding.is_some_and(|row| row.frozen),
            lon: building.lon,
            lat: building.lat,
            zoning: city.zoning.clone(),
            tz: city.tz.clone(),
        })
    }

    pub(crate) fn account_snap(&self, id: AccountId) -> Option<AccountSnap> {
        self.accounts.get(&id).cloned()
    }

    pub(crate) fn avatar_snap(&self, id: AccountId) -> Option<AvatarSnap> {
        self.avatars.get(&id).cloned()
    }

    pub(crate) fn save_avatar(&mut self, avatar: &AvatarSnap) {
        self.avatars.insert(avatar.account_id, avatar.clone());
    }

    pub(crate) fn city_snap(&self, id: CityId) -> Option<CitySnap> {
        self.cities.get(&id).map(|row| CitySnap {
            city_id: id,
            name: row.name.clone(),
            tz: row.tz.clone(),
            lon: row.lon,
            lat: row.lat,
            country: row.country.clone(),
            wage_index: row.wage_index,
            zoning: row.zoning.clone(),
        })
    }

    #[allow(clippy::unused_self)] // mirrors the Postgres-backed signature
    pub(crate) fn reality(&self) -> RealitySnapshot {
        RealitySnapshot::sample()
    }

    pub(crate) fn charge(
        &mut self,
        account: AccountId,
        amount: i64,
        idem: Uuid,
    ) -> Result<(), crate::error::ApiError> {
        if amount == 0 {
            return Ok(());
        }
        if let Some(previous) = self.ledger.get(&idem) {
            return if *previous == amount {
                Ok(())
            } else {
                Err(crate::error::ApiError::Conflict)
            };
        }
        let row = self
            .accounts
            .get_mut(&account)
            .ok_or(crate::error::ApiError::NotFound)?;
        if row.balance < amount {
            return Err(crate::error::ApiError::InsufficientFunds {
                needed: Some(amount),
            });
        }
        row.balance -= amount;
        self.ledger.insert(idem, amount);
        Ok(())
    }

    pub(crate) fn balance_of(&self, account: AccountId) -> Option<i64> {
        self.accounts.get(&account).map(|row| row.balance)
    }

    pub(crate) fn open_on_plot(&self, plot: &PlotId) -> Option<BusinessId> {
        self.businesses.values().find_map(|biz| {
            if biz.plot_id == *plot && biz.status == terra_core::domain::BusinessStatus::Open {
                Some(biz.business_id)
            } else {
                None
            }
        })
    }

    pub(crate) fn insert_business(&mut self, biz: BizSnap) {
        self.businesses.insert(biz.business_id, biz);
    }

    pub(crate) fn business(&self, id: BusinessId) -> Option<BizSnap> {
        self.businesses.get(&id).cloned()
    }

    pub(crate) fn save_business(&mut self, biz: &BizSnap) {
        self.businesses.insert(biz.business_id, biz.clone());
    }

    pub(crate) fn hourly(&self, id: BusinessId) -> Vec<HourSnap> {
        self.hourly
            .iter()
            .filter(|(biz, _)| *biz == id)
            .map(|(_, row)| row.clone())
            .collect()
    }

    pub(crate) fn regulars(&self, id: BusinessId) -> i64 {
        let place = id.to_string();
        let count = self
            .familiar
            .iter()
            .filter(|((_, key), row)| key == &place && row.level >= 2)
            .count();
        i64::try_from(count).unwrap_or(i64::MAX)
    }

    pub(crate) fn employees(&self, id: BusinessId) -> Vec<AccountId> {
        self.avatars
            .values()
            .filter(|avatar| avatar.workplace_business_id == Some(id))
            .map(|avatar| avatar.account_id)
            .collect()
    }

    pub(crate) fn pois_on_plot(&self, plot: &PlotId) -> Vec<PoiSnap> {
        let mut rows: Vec<_> = self
            .pois
            .values()
            .filter(|poi| poi.plot_id.as_ref() == Some(plot))
            .cloned()
            .collect();
        rows.sort_by(|left, right| left.poi_id.as_str().cmp(right.poi_id.as_str()));
        rows
    }

    pub(crate) fn poi_snap(&self, id: &PoiId) -> Option<PoiSnap> {
        self.pois.get(id).cloned()
    }

    pub(crate) fn pois_within(&self, lon: f64, lat: f64, radius_m: f64) -> Vec<PoiSnap> {
        let mut rows: Vec<_> = self
            .pois
            .values()
            .filter_map(|poi| {
                let distance = rules::distance_m((lon, lat), (poi.lon, poi.lat));
                (distance <= radius_m).then_some((distance, poi.clone()))
            })
            .collect();
        rows.sort_by(|left, right| {
            left.0
                .partial_cmp(&right.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| left.1.poi_id.as_str().cmp(right.1.poi_id.as_str()))
        });
        rows.into_iter().map(|(_, poi)| poi).collect()
    }

    pub(crate) fn nearest_poi<F>(
        &self,
        lon: f64,
        lat: f64,
        radius_m: f64,
        mut keep: F,
    ) -> Option<PoiSnap>
    where
        F: FnMut(&PoiSnap) -> bool,
    {
        self.pois
            .values()
            .filter(|poi| keep(poi))
            .filter_map(|poi| {
                let distance = rules::distance_m((lon, lat), (poi.lon, poi.lat));
                (distance <= radius_m).then_some((distance, poi))
            })
            .min_by(|left, right| {
                left.0
                    .partial_cmp(&right.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| left.1.poi_id.as_str().cmp(right.1.poi_id.as_str()))
            })
            .map(|(_, poi)| poi.clone())
    }

    pub(crate) fn candidates(&self, city: CityId) -> Vec<Candidate> {
        let mut out = Vec::new();
        for poi in self.pois.values() {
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
                name: poi.name.clone().unwrap_or_default(),
                category,
                lon: poi.lon,
                lat: poi.lat,
                city_id: poi.city_id,
                visits: 0,
            });
        }
        for biz in self.businesses.values() {
            if biz.city_id != city || biz.status != terra_core::domain::BusinessStatus::Open {
                continue;
            }
            let Some(plot) = self.buildings.get(&biz.plot_id) else {
                continue;
            };
            out.push(Candidate {
                id: biz.business_id.to_string(),
                kind: String::from("business"),
                name: String::new(),
                category: biz.category.to_string(),
                lon: plot.lon,
                lat: plot.lat,
                city_id: biz.city_id,
                visits: 0,
            });
        }
        out
    }

    pub(crate) fn visits(&self, account: AccountId, place: &str) -> (i32, i16) {
        self.familiar
            .get(&(account, place.to_owned()))
            .map_or((0, 0), |row| (row.visits, row.level))
    }

    pub(crate) fn places(&self, account: AccountId) -> Vec<(String, i32, i16)> {
        let mut rows: Vec<_> = self
            .familiar
            .iter()
            .filter(|((owner, _), _)| *owner == account)
            .map(|((_, place), row)| (place.clone(), row.visits, row.level))
            .collect();
        rows.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
        rows
    }

    pub(crate) fn locate(&self, place: &str) -> Option<(String, String, f64, f64)> {
        if let Ok(poi_id) = PoiId::new(place)
            && let Some(poi) = self.pois.get(&poi_id)
        {
            let category = poi
                .category
                .map(|item| item.to_string())
                .or_else(|| poi.civic_kind.map(|item| item.to_string()))
                .unwrap_or_default();
            return Some((
                poi.name.clone().unwrap_or_default(),
                category,
                poi.lon,
                poi.lat,
            ));
        }
        if let Ok(id) = place.parse::<BusinessId>()
            && let Some(biz) = self.businesses.get(&id)
            && let Some(plot) = self.buildings.get(&biz.plot_id)
        {
            return Some((String::new(), biz.category.to_string(), plot.lon, plot.lat));
        }
        None
    }

    pub(crate) fn choice(
        &self,
        account: AccountId,
        day: NaiveDate,
        slot: DailySlot,
    ) -> Option<(Vec<ChoiceOption>, Option<String>)> {
        self.choices
            .get(&(account, day, slot))
            .map(|row| (row.options.clone(), row.chosen.clone()))
    }

    pub(crate) fn save_choice(
        &mut self,
        account: AccountId,
        day: NaiveDate,
        slot: DailySlot,
        options: Vec<ChoiceOption>,
    ) {
        self.choices
            .entry((account, day, slot))
            .or_insert(ChoiceRow {
                options,
                chosen: None,
            });
    }

    pub(crate) fn choose(
        &mut self,
        account: AccountId,
        day: NaiveDate,
        slot: DailySlot,
        option_id: &str,
    ) -> Result<(), crate::error::ApiError> {
        let row = self
            .choices
            .get_mut(&(account, day, slot))
            .ok_or(crate::error::ApiError::NotFound)?;
        if row.chosen.is_some() {
            return Err(crate::error::ApiError::Conflict);
        }
        if !row.options.iter().any(|option| option.id == option_id) {
            return Err(super::fail::validation("option_id"));
        }
        row.chosen = Some(option_id.to_owned());
        Ok(())
    }

    pub(crate) fn diary(&self, account: AccountId, from: NaiveDate) -> Vec<DiaryDay> {
        let Some(rows) = self.diary.get(&account) else {
            return Vec::new();
        };
        let mut by_day: BTreeMap<NaiveDate, Vec<(i16, Value)>> = BTreeMap::new();
        for row in rows {
            if row.day >= from {
                by_day
                    .entry(row.day)
                    .or_default()
                    .push((row.seq, row.fact.clone()));
            }
        }
        by_day
            .into_iter()
            .rev()
            .map(|(day, mut facts)| {
                facts.sort_by_key(|(seq, _)| *seq);
                DiaryDay {
                    day,
                    facts: facts.into_iter().map(|(_, fact)| fact).collect(),
                }
            })
            .collect()
    }

    pub(crate) fn stamps(&self, account: AccountId, city: CityId) -> Vec<String> {
        let mut stamps: Vec<_> = self
            .stamps
            .iter()
            .filter(|(owner, row)| *owner == account && row.city_id == city)
            .map(|(_, row)| row.stamp.clone())
            .collect();
        stamps.sort();
        stamps.dedup();
        stamps
    }

    pub(crate) fn friends(&self, account: AccountId) -> Vec<(AccountId, String, i16, i32)> {
        let mut rows = Vec::new();
        for friend in &self.friends {
            if friend.level < 1 {
                continue;
            }
            let other = if friend.a == account {
                friend.b
            } else if friend.b == account {
                friend.a
            } else {
                continue;
            };
            let Some(name) = self
                .accounts
                .get(&other)
                .map(|row| row.display_name.clone())
            else {
                continue;
            };
            rows.push((other, name, friend.level, friend.meets));
        }
        rows.sort_by(|left, right| right.2.cmp(&left.2).then_with(|| left.0.cmp(&right.0)));
        rows
    }

    pub(crate) fn notify(&mut self, account: AccountId, kind: &str, payload: Value) {
        self.notes.push(Note {
            account_id: account,
            kind: kind.to_owned(),
            payload,
        });
    }

    /// Moves a trip into the past by `secs`, as if that much time had gone by.
    pub(crate) fn age_travel(&mut self, account: AccountId, secs: i64) {
        if let Some(travel) = self
            .avatars
            .get_mut(&account)
            .and_then(|avatar| avatar.travel.as_mut())
        {
            travel.depart -= chrono::TimeDelta::seconds(secs);
            travel.arrive -= chrono::TimeDelta::seconds(secs);
        }
    }

    pub(crate) fn notes_for(&self, account: AccountId) -> Vec<Note> {
        self.notes
            .iter()
            .filter(|note| note.account_id == account)
            .cloned()
            .collect()
    }

    /// Business name parts are filled by the service. This returns the row's category
    /// so a candidate can be named later.
    pub(crate) fn business_parts(&self, id: BusinessId) -> Option<BizSnap> {
        self.business(id)
    }

    pub(crate) fn plot_point(&self, plot: &PlotId) -> Option<(f64, f64, CityId)> {
        self.buildings
            .get(plot)
            .map(|row| (row.lon, row.lat, row.city_id))
    }
}
