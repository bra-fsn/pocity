//! Debounced export of dirty cities and tiles.
//!
//! A dirty city re-exports every tile that contains a holding, business, or
//! rental. Those tables have no reliable `updated` column, and listing a
//! rental does not have to post a ledger row, so filtering on `tick_hour`
//! would miss updates. A laptop city has few game tiles; one centroid query
//! plus a per-tile write is the complete choice. A city event with a `plot_id`
//! also marks that tile, including the tile a plot just left.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use anyhow::Context;
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use terra_core::cel::CompiledBundle;
use terra_core::domain::GameHour;
use terra_core::reality::RealitySnapshot;

use crate::events::EventLog;
use crate::model::{
    CityFile, CityMetrics, HASH_KEY, INDEX_KEY, IndexCity, IndexFile, PlotLayerStatus, PlotSnap,
    PublicEvent, RentalsSnap, Rules, TileFile, city_key, tile_key,
};
use crate::npc::{self, Vacancy};
use crate::objects::{SnapshotObjects, content_hash};
use crate::source::{CityRecord, CityStateRow, GamePlot, SnapshotSource};
use crate::tiles::Tile;

/// Cities and tiles waiting for the next flush.
#[derive(Debug, Default, Clone)]
pub struct DirtySet {
    /// Cities whose snapshot and game tiles should be rewritten.
    pub cities: BTreeSet<i64>,
    /// Tiles named by a city event, in addition to the city's game tiles.
    pub tiles: BTreeSet<(i64, u32, u32)>,
    /// Flush as soon as the current batch is applied. Set by `world.tick.hour_done`.
    pub flush_now: bool,
}

impl DirtySet {
    /// Nothing is waiting.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.cities.is_empty() && self.tiles.is_empty() && !self.flush_now
    }

    /// Drops every mark. Called after a successful flush.
    pub fn clear(&mut self) {
        self.cities.clear();
        self.tiles.clear();
        self.flush_now = false;
    }
}

/// What one flush wrote.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FlushReport {
    /// City documents considered.
    pub cities: usize,
    /// Objects whose bytes changed.
    pub written: usize,
    /// Objects left in place because the hash matched.
    pub skipped: usize,
    /// Tile objects removed.
    pub deleted: usize,
}

/// Hashes, event rings, and the per-day NPC vacancy cache.
#[derive(Debug, Default)]
pub struct Publisher {
    events: EventLog,
    hours: BTreeMap<i64, DateTime<Utc>>,
    metrics: BTreeMap<i64, CityMetrics>,
    index_hour: Option<DateTime<Utc>>,
    hashes: BTreeMap<String, String>,
    city_tiles: BTreeMap<i64, BTreeSet<Tile>>,
    npc_cache: HashMap<NpcKey, Vec<Vacancy>>,
    manifest_dirty: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct NpcKey {
    city_id: i64,
    x: u32,
    y: u32,
    day: NaiveDate,
}

impl Publisher {
    /// Empty publisher.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a `world.tick.done` payload.
    pub fn note_tick(&mut self, city_id: i64, hour: DateTime<Utc>, metrics: Option<CityMetrics>) {
        let hour = GameHour::containing(hour).start();
        self.hours.insert(city_id, hour);
        if let Some(metrics) = metrics {
            self.metrics.insert(city_id, metrics);
        }
    }

    /// Records the hour from `world.tick.hour_done`.
    pub fn note_hour(&mut self, hour: DateTime<Utc>) {
        self.index_hour = Some(GameHour::containing(hour).start());
    }

    /// Appends a public city event.
    pub fn note_event(&mut self, city_id: i64, event: PublicEvent) {
        self.events.push(city_id, event);
    }

    /// Loads `snap/.hashes.json` when it exists.
    ///
    /// # Errors
    ///
    /// Returns an error when the object store read fails. A missing or unreadable
    /// manifest starts empty, so the next flush rewrites.
    pub async fn load_manifest<O: SnapshotObjects>(&mut self, objects: &O) -> anyhow::Result<()> {
        let Some(bytes) = objects.get_json(HASH_KEY).await? else {
            return Ok(());
        };
        match serde_json::from_slice::<ManifestFile>(&bytes) {
            Ok(file) => {
                self.hashes = file.objects;
                self.city_tiles = decode_tiles(&file.tiles);
                self.manifest_dirty = false;
            }
            Err(err) => {
                tracing::warn!(error = %err, "ignoring unreadable hash manifest");
            }
        }
        Ok(())
    }

    /// Exports `dirty` and clears it on success.
    ///
    /// # Errors
    ///
    /// Returns an error when a read or a write fails. `dirty` is left in place
    /// so the next flush retries.
    pub async fn flush<S, O>(
        &mut self,
        dirty: &mut DirtySet,
        source: &S,
        objects: &O,
        bundle: Option<&CompiledBundle>,
        now: DateTime<Utc>,
    ) -> anyhow::Result<FlushReport>
    where
        S: SnapshotSource,
        O: SnapshotObjects,
    {
        let mut report = FlushReport::default();
        let mut city_ids = dirty.cities.clone();
        for (city_id, _, _) in &dirty.tiles {
            city_ids.insert(*city_id);
        }
        let explicit = dirty.tiles.clone();
        let write_index = dirty.flush_now || !city_ids.is_empty();

        for city_id in city_ids {
            self.flush_city(
                city_id,
                &explicit,
                source,
                objects,
                bundle,
                now,
                &mut report,
            )
            .await?;
        }
        if write_index {
            self.write_index(source, objects, now, &mut report).await?;
        }
        self.save_manifest(objects).await?;
        dirty.clear();
        Ok(report)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one flush step; the arguments are independent inputs"
    )]
    async fn flush_city<S, O>(
        &mut self,
        city_id: i64,
        explicit: &BTreeSet<(i64, u32, u32)>,
        source: &S,
        objects: &O,
        bundle: Option<&CompiledBundle>,
        now: DateTime<Utc>,
        report: &mut FlushReport,
    ) -> anyhow::Result<()>
    where
        S: SnapshotSource,
        O: SnapshotObjects,
    {
        let Some(record) = source.city(city_id).await? else {
            tracing::warn!(city_id, "skipping city missing from the registry");
            return Ok(());
        };
        let hour = self
            .hours
            .get(&city_id)
            .copied()
            .or(record.metrics_hour)
            .unwrap_or_else(|| GameHour::containing(now).start());
        self.hours.insert(city_id, hour);
        let city_file = build_city(&record, hour, &self.events, &self.metrics, bundle, now);
        self.write_json(objects, &city_key(city_id), &city_file, report)
            .await?;

        let mut tiles = source.tiles_with_game_rows(city_id).await?;
        for (marked_city, x, y) in explicit {
            if *marked_city == city_id {
                tiles.push(Tile { x: *x, y: *y });
            }
        }
        if let Some(previous) = self.city_tiles.get(&city_id) {
            tiles.extend(previous.iter().copied());
        }
        tiles.sort_unstable();
        tiles.dedup();

        let mut kept = BTreeSet::new();
        let mut realities = HashMap::new();
        for tile in tiles {
            if self
                .publish_tile(
                    &record,
                    tile,
                    hour,
                    source,
                    objects,
                    bundle,
                    &mut realities,
                    report,
                )
                .await?
            {
                kept.insert(tile);
            }
        }
        if self.city_tiles.get(&city_id) != Some(&kept) {
            self.city_tiles.insert(city_id, kept);
            self.manifest_dirty = true;
        }
        report.cities += 1;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn publish_tile<S, O>(
        &mut self,
        record: &CityRecord,
        tile: Tile,
        hour: DateTime<Utc>,
        source: &S,
        objects: &O,
        bundle: Option<&CompiledBundle>,
        realities: &mut HashMap<String, Option<RealitySnapshot>>,
        report: &mut FlushReport,
    ) -> anyhow::Result<bool>
    where
        S: SnapshotSource,
        O: SnapshotObjects,
    {
        let plots = source.game_plots_in_tile(tile).await?;
        let owned: HashSet<String> = plots.iter().map(|plot| plot.plot_id.clone()).collect();
        let vacancies = self
            .npc_vacancies(record, tile, hour, &owned, source, bundle, realities)
            .await?;
        let mut snap_plots = BTreeMap::new();
        let mut rentals = RentalsSnap::empty();
        for plot in &plots {
            for rent in &plot.listed_rents {
                rentals.add(1, Some(*rent));
            }
            if let Some(snap) = plot_snap(plot) {
                snap_plots.insert(plot.plot_id.clone(), snap);
            }
        }
        for vacancy in &vacancies {
            if vacancy.units > 0 {
                rentals.add(u64::from(vacancy.units), vacancy.rent_centi);
            }
        }
        let key = tile_key(tile.x, tile.y);
        if snap_plots.is_empty() && rentals.count == 0 {
            objects.delete(&key).await?;
            if self.hashes.remove(&key).is_some() {
                self.manifest_dirty = true;
                report.deleted += 1;
            }
            return Ok(false);
        }
        let file = TileFile {
            hour,
            plots: snap_plots,
            rentals,
        };
        self.write_json(objects, &key, &file, report).await?;
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    async fn npc_vacancies<S: SnapshotSource>(
        &mut self,
        record: &CityRecord,
        tile: Tile,
        hour: DateTime<Utc>,
        owned: &HashSet<String>,
        source: &S,
        bundle: Option<&CompiledBundle>,
        realities: &mut HashMap<String, Option<RealitySnapshot>>,
    ) -> anyhow::Result<Vec<Vacancy>> {
        let day = local_date(hour, &record.tz);
        self.npc_cache
            .retain(|key, _| key.day >= day.pred_opt().unwrap_or(day));
        let key = NpcKey {
            city_id: record.city_id,
            x: tile.x,
            y: tile.y,
            day,
        };
        if !self.npc_cache.contains_key(&key) {
            let buildings = source.residential_buildings_in_tile(tile, 8_000).await?;
            let facts = npc::city_facts(record, bundle, hour);
            let reality = self.reality_for(source, realities, &record.country).await?;
            let rows = npc::vacancies_for(
                &buildings,
                &facts,
                (record.lon, record.lat),
                reality.as_ref(),
                bundle,
                day,
            );
            self.npc_cache.insert(key.clone(), rows);
        }
        Ok(self
            .npc_cache
            .get(&key)
            .into_iter()
            .flatten()
            .filter(|row| !owned.contains(&row.plot_id))
            .cloned()
            .collect())
    }

    async fn reality_for<S: SnapshotSource>(
        &self,
        source: &S,
        cache: &mut HashMap<String, Option<RealitySnapshot>>,
        country: &str,
    ) -> anyhow::Result<Option<RealitySnapshot>> {
        if let Some(found) = cache.get(country) {
            return Ok(found.clone());
        }
        let loaded = source.reality(country).await?;
        cache.insert(country.to_owned(), loaded.clone());
        Ok(loaded)
    }

    async fn write_index<S, O>(
        &mut self,
        source: &S,
        objects: &O,
        now: DateTime<Utc>,
        report: &mut FlushReport,
    ) -> anyhow::Result<()>
    where
        S: SnapshotSource,
        O: SnapshotObjects,
    {
        let active = source.active_cities().await?;
        let hour = self
            .index_hour
            .or_else(|| self.hours.values().max().copied())
            .unwrap_or_else(|| GameHour::containing(now).start());
        let cities = active
            .into_iter()
            .map(|city| IndexCity {
                city_id: city.city_id,
                name: city.name,
                members: city.members,
                lon: city.lon,
                lat: city.lat,
                updated_hour: self.hours.get(&city.city_id).copied().unwrap_or(hour),
            })
            .collect();
        let file = IndexFile { hour, cities };
        self.write_json(objects, INDEX_KEY, &file, report).await
    }

    async fn write_json<O: SnapshotObjects>(
        &mut self,
        objects: &O,
        key: &str,
        value: &impl Serialize,
        report: &mut FlushReport,
    ) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec(value).with_context(|| format!("encode {key}"))?;
        let hash = content_hash(&bytes);
        if self.hashes.get(key) == Some(&hash) {
            report.skipped += 1;
            return Ok(());
        }
        objects.put_json(key, &bytes).await?;
        self.hashes.insert(key.to_owned(), hash);
        self.manifest_dirty = true;
        report.written += 1;
        Ok(())
    }

    async fn save_manifest<O: SnapshotObjects>(&mut self, objects: &O) -> anyhow::Result<()> {
        if !self.manifest_dirty {
            return Ok(());
        }
        let file = ManifestFile {
            objects: self.hashes.clone(),
            tiles: encode_tiles(&self.city_tiles),
        };
        let bytes = serde_json::to_vec(&file).context("encode hash manifest")?;
        objects.put_json(HASH_KEY, &bytes).await?;
        self.manifest_dirty = false;
        Ok(())
    }
}

fn build_city(
    record: &CityRecord,
    hour: DateTime<Utc>,
    events: &EventLog,
    event_metrics: &BTreeMap<i64, CityMetrics>,
    bundle: Option<&CompiledBundle>,
    now: DateTime<Utc>,
) -> CityFile {
    let (rules, members, npc_council, metrics) = match &record.state {
        Some(state) => (
            rules_from_state(state),
            i64::from(state.members),
            state.npc_council,
            parse_metrics(record.metrics.clone())
                .or_else(|| event_metrics.get(&record.city_id).cloned()),
        ),
        None => (
            default_rules(bundle),
            0,
            true,
            event_metrics.get(&record.city_id).cloned(),
        ),
    };
    CityFile {
        city_id: record.city_id,
        hour,
        rules,
        members,
        council: record.council.clone(),
        npc_council,
        metrics: metrics.unwrap_or_default(),
        events_24h: events.events_24h(record.city_id, now),
    }
}

fn rules_from_state(state: &CityStateRow) -> Rules {
    Rules {
        property_tax_rate: state.property_tax_rate,
        sales_tax_rate: state.sales_tax_rate,
        zoning: state.zoning.clone(),
        inactivity_n: u32::try_from(state.inactivity_n.max(0)).unwrap_or(0),
        budget: state.budget.clone(),
    }
}

fn default_rules(bundle: Option<&CompiledBundle>) -> Rules {
    let property = bundle.map_or(0.006, |item| {
        item.bundle().economy.default_taxes.property_rate_per_year
    });
    let sales = bundle.map_or(0.08, |item| item.bundle().economy.default_taxes.sales_rate);
    let inactivity = bundle.map_or(5, |item| item.bundle().civic.levers.inactivity_n.default);
    let budget = bundle.map_or_else(|| serde_json::json!({}), equal_budget);
    Rules {
        property_tax_rate: property,
        sales_tax_rate: sales,
        zoning: serde_json::json!({}),
        inactivity_n: inactivity,
        budget,
    }
}

fn equal_budget(bundle: &CompiledBundle) -> serde_json::Value {
    let lever = &bundle.bundle().civic.levers.budget;
    let count = u32::try_from(lever.items.len()).unwrap_or(1).max(1);
    let share = lever.sum / f64::from(count);
    let mut map = serde_json::Map::new();
    for item in &lever.items {
        map.insert(item.clone(), serde_json::json!(share));
    }
    serde_json::Value::Object(map)
}

fn parse_metrics(value: Option<serde_json::Value>) -> Option<CityMetrics> {
    let value = value?;
    match serde_json::from_value(value) {
        Ok(metrics) => Some(metrics),
        Err(err) => {
            tracing::warn!(error = %err, "ignoring city metrics");
            None
        }
    }
}

fn plot_snap(plot: &GamePlot) -> Option<PlotSnap> {
    let status = PlotLayerStatus::parse(&plot.status)?;
    let (rent, vacant) = if plot.listed_rents.is_empty() {
        (None, None)
    } else {
        (plot.listed_rents.iter().copied().min(), Some(1_u8))
    };
    let name = plot.display_name.clone().filter(|value| !value.is_empty());
    Some(PlotSnap {
        s: status,
        o: name,
        oid: plot.owner.clone(),
        b: plot.category.clone(),
        r: rent,
        v: vacant,
        fs: if status == PlotLayerStatus::Bankrupt {
            plot.fire_sale_price
        } else {
            None
        },
        c: [plot.lon, plot.lat],
        g: plot.ring.clone(),
        h: plot.height_m,
    })
}

fn local_date(ts: DateTime<Utc>, tz_name: &str) -> NaiveDate {
    match tz_name.parse::<Tz>() {
        Ok(tz) => ts.with_timezone(&tz).date_naive(),
        Err(_) => ts.date_naive(),
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ManifestFile {
    objects: BTreeMap<String, String>,
    tiles: BTreeMap<String, Vec<[u32; 2]>>,
}

fn encode_tiles(tiles: &BTreeMap<i64, BTreeSet<Tile>>) -> BTreeMap<String, Vec<[u32; 2]>> {
    tiles
        .iter()
        .map(|(city_id, set)| {
            let coords = set.iter().map(|tile| [tile.x, tile.y]).collect();
            (city_id.to_string(), coords)
        })
        .collect()
}

fn decode_tiles(tiles: &BTreeMap<String, Vec<[u32; 2]>>) -> BTreeMap<i64, BTreeSet<Tile>> {
    let mut out = BTreeMap::new();
    for (city_id, coords) in tiles {
        let Ok(city_id) = city_id.parse::<i64>() else {
            continue;
        };
        let set = coords
            .iter()
            .map(|pair| Tile {
                x: pair[0],
                y: pair[1],
            })
            .collect();
        out.insert(city_id, set);
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::objects::MemoryObjects;
    use crate::source::{ActiveCity, NpcBuilding, SnapshotSource};
    use crate::tiles;

    struct Fake {
        record: CityRecord,
        plots: Mutex<Vec<GamePlot>>,
    }

    impl SnapshotSource for Fake {
        async fn active_cities(&self) -> anyhow::Result<Vec<ActiveCity>> {
            Ok(vec![ActiveCity {
                city_id: self.record.city_id,
                name: self.record.name.clone(),
                members: 1,
                lon: self.record.lon,
                lat: self.record.lat,
            }])
        }

        async fn city(&self, city_id: i64) -> anyhow::Result<Option<CityRecord>> {
            Ok((city_id == self.record.city_id).then(|| self.record.clone()))
        }

        async fn tiles_with_game_rows(&self, _city_id: i64) -> anyhow::Result<Vec<Tile>> {
            let plots = self.plots.lock().unwrap();
            let mut tiles = Vec::new();
            for plot in plots.iter() {
                if let Some(tile) = tiles::tile_of(plot.lon, plot.lat) {
                    tiles.push(tile);
                }
            }
            Ok(tiles)
        }

        async fn game_plots_in_tile(&self, tile: Tile) -> anyhow::Result<Vec<GamePlot>> {
            let plots = self.plots.lock().unwrap();
            Ok(plots
                .iter()
                .filter(|plot| tiles::contains(tile, plot.lon, plot.lat))
                .cloned()
                .collect())
        }

        async fn residential_buildings_in_tile(
            &self,
            _tile: Tile,
            _limit: i64,
        ) -> anyhow::Result<Vec<NpcBuilding>> {
            Ok(Vec::new())
        }

        async fn centroid(&self, _plot_id: &str) -> anyhow::Result<Option<(f64, f64)>> {
            Ok(None)
        }

        async fn reality(&self, _country: &str) -> anyhow::Result<Option<RealitySnapshot>> {
            Ok(None)
        }
    }

    fn sample() -> (Fake, Tile) {
        let lon = 19.05;
        let lat = 47.5;
        let tile = tiles::tile_of(lon, lat).unwrap();
        let record = CityRecord {
            city_id: 1_244_004,
            name: "Budapest".to_owned(),
            tz: "Europe/Budapest".to_owned(),
            country: "HU".to_owned(),
            lon,
            lat,
            population: Some(1_000_000),
            area_km2: 525.0,
            state: Some(CityStateRow {
                members: 1,
                property_tax_rate: 0.006,
                sales_tax_rate: 0.08,
                zoning: serde_json::json!({}),
                inactivity_n: 5,
                npc_council: true,
                budget: serde_json::json!({"parks": 0.34}),
                price_index: 1.0,
                wage_index: 1.0,
                vacancy_rate: 0.05,
            }),
            metrics: Some(serde_json::json!({"members": 1, "avatars_present": 1})),
            metrics_hour: Some(
                DateTime::parse_from_rfc3339("2026-12-10T21:00:00Z")
                    .unwrap()
                    .with_timezone(&Utc),
            ),
            council: vec!["Sunny Bear".to_owned()],
        };
        let plot = GamePlot {
            plot_id: "w1".to_owned(),
            status: "owned".to_owned(),
            owner: Some("00000000-0000-7000-8000-000000000018".to_owned()),
            display_name: Some("Sunny Bear".to_owned()),
            category: Some("cafe".to_owned()),
            fire_sale_price: None,
            height_m: Some(12.0),
            lon,
            lat,
            ring: vec![[lon, lat], [lon + 0.000_1, lat], [lon, lat]],
            listed_rents: vec![5_000],
        };
        (
            Fake {
                record,
                plots: Mutex::new(vec![plot]),
            },
            tile,
        )
    }

    #[tokio::test]
    async fn hash_skip_and_delete_empty_tile() {
        let (fake, tile) = sample();
        let objects = MemoryObjects::new();
        let mut publisher = Publisher::new();
        let now = DateTime::parse_from_rfc3339("2026-12-10T21:30:00Z")
            .unwrap()
            .with_timezone(&Utc);
        publisher.note_tick(fake.record.city_id, now, None);
        let mut dirty = DirtySet::default();
        dirty.cities.insert(fake.record.city_id);
        let first = publisher
            .flush(&mut dirty, &fake, &objects, None, now)
            .await
            .unwrap();
        assert!(dirty.is_idle());
        assert_eq!(first.written, 3);
        assert!(objects.contains(&city_key(fake.record.city_id)));
        assert!(objects.contains(&tile_key(tile.x, tile.y)));
        let tile_body = objects
            .get_json(&tile_key(tile.x, tile.y))
            .await
            .unwrap()
            .unwrap();
        let parsed: TileFile = serde_json::from_slice(&tile_body).unwrap();
        assert_eq!(parsed.plots["w1"].s, PlotLayerStatus::Owned);
        assert_eq!(parsed.plots["w1"].o.as_deref(), Some("Sunny Bear"));
        assert_eq!(parsed.plots["w1"].r, Some(5_000));
        assert_eq!(parsed.plots["w1"].v, Some(1));
        assert_eq!(parsed.rentals.count, 1);
        assert_eq!(parsed.rentals.min, Some(5_000));

        let puts = objects.puts();
        dirty.cities.insert(fake.record.city_id);
        let second = publisher
            .flush(&mut dirty, &fake, &objects, None, now)
            .await
            .unwrap();
        assert_eq!(second.skipped, 3);
        assert_eq!(objects.puts(), puts);

        fake.plots.lock().unwrap().clear();
        dirty.cities.insert(fake.record.city_id);
        let third = publisher
            .flush(&mut dirty, &fake, &objects, None, now)
            .await
            .unwrap();
        assert_eq!(third.deleted, 1);
        assert!(!objects.contains(&tile_key(tile.x, tile.y)));
    }
}
