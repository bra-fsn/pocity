# 05 — OSM plot registry import

**Wave:** 1.
**Depends on:** T01 (Postgres, the `registry` schema and role, the
compose service `registry-import`).
**Owns:** `services/registry/**`.

## Goal

Build the `registry` schema from an OSM extract (Hungary by default):
buildings with **stable IDs**, POIs matched to buildings, cities with
limits and time zones, and a slope/buildability value per building. The
game's world of plots, businesses and cities comes from here.

## Read first

- [contracts/db.md](../../../reference/contracts/db.md): the `registry` schema, which is
  exact;
- [contracts/domain.md](../../../reference/contracts/domain.md): IDs and enums;
- `web/js/city/poi-categories.js`: the existing tag → category mapping,
  to port faithfully;
- [docs/explanation/city-engine.md](../../../explanation/city-engine.md): how the client matches POIs
  today.

## Spec

**Container:** `services/registry/Dockerfile`, based on Debian with
`osm2pgsql` (≥ 1.11, flex output), `osmium-tool`, `python3`, `psycopg`,
`gdal-bin`, `curl`.

**Entrypoint:** `run.sh`, which:
1. Downloads `OSM_EXTRACT_URL` into a volume cache, skipping the download
   if the file's `md5` matches the server's `.md5`. Writes
   `registry.import_meta`.
2. Runs **osm2pgsql flex** (`registry.lua`) into staging tables
   `registry._b`, `_p`, `_admin`, `_landuse`, `_water`.
   - Buildings: `building=*` ways and multipolygon relations. Keep
     `height`, `building:levels`, `building` and `addr:*`.
   - POIs: nodes, plus the centroids of ways/relations with any
     `amenity|shop|tourism|leisure|office|craft|healthcare` tag. Keep
     `name` and all `name:xx`.
   - Admin boundaries: `boundary=administrative`, with `admin_level`
     between 2 and 10, plus `name`, `name:xx`, `population`,
     `ISO3166-1`/`-2`.
   - Landuse polygons and water polygons (for the water test).
3. **Post-processing SQL** (`post.sql`), run in a single transaction,
   swapping the new tables in atomically by renaming:
   - **`registry.cities`:**
     - Take admin_level 8 relations.
     - Where a country has no level 8 inside an area, use 7.
     - **Budapest exception:** Budapest's districts are level 9, the
       city is level 6 — take the relation with
       `name=Budapest`, `admin_level=6`. Implement it generically: a
       level-6 or level-7 relation **whose children are level-9
       districts and that has no level-8 relations inside it** counts as
       a city.
     - `country` comes from the containing level-2 boundary's
       `ISO3166-1`.
     - `tz`: use a bundled timezone-boundary dataset
       (timezone-boundary-builder GeoJSON, downloaded at build time,
       version pinned) and take the time zone under the centroid.
     - `center` = the `place=city|town|village` node with the same name
       inside the polygon, or else `ST_PointOnSurface`.
   - **`registry.buildings`:**
     - `plot_id` = `w<id>` / `r<id>`.
     - `geom` is the MultiPolygon in 4326; `centroid` uses
       `ST_PointOnSurface`.
     - `area_m2` = `ST_Area(geom::geography)`.
     - `height_m` = the `height` tag, else `levels × 3.2`, else null.
     - `city_id` by centroid-in-city.
     - `landuse` = the landuse class under the centroid.
     - `address` = `addr:street` + ` ` + `addr:housenumber`.
   - **`registry.pois`:**
     - Map `osm_key`/`osm_value` to `category` with the same mapping as
       `poi-categories.js`, and to `civic_kind` for civic tags (school,
       hospital, townhall, place_of_worship, and so on).
     - Match `plot_id` by point-in-building. If there's none, take the
       nearest building within 8 m (`ST_DWithin` on geography).
   - **Building `kind`, `category` and `civic_kind`:**
     - `category` = the primary business category among the matched
       POIs. Rank by a fixed priority order: hotel, groceries,
       restaurant, cafe, bar, then the rest alphabetically. Document it.
     - `civic_kind`: from matched civic POIs, or from the building tag
       itself (`building=school|hospital|church|…`).
     - `kind`:
       - `civic` if there is a civic kind;
       - `commercial` if there are business POIs and the building tag or
         landuse is commercial/retail;
       - `mixed` if there are business POIs in a residential context;
       - `residential` for `apartments|house|residential|detached|terrace`,
         or a residential landuse;
       - `industrial` for industrial;
       - otherwise `other`.
4. **Elevation and slope** (`slope.py`), for buildings in the extract:
   - Fetch the **AWS Terrarium z14 tiles** covering the buildings
     (`https://s3.amazonaws.com/elevation-tiles-prod/terrarium/14/x/y.png`;
     open data, no key). Cache them in the shared volume at
     `/tilecache/terrarium/{z}/{x}/{y}.png` (the same layout T06 uses), and
     fetch at most 8 in parallel. Decode: `r*256 + g + b/256 - 32768`.
   - For each building, sample elevation at the polygon's vertices and
     centroid (bilinear):
     - `base_m` = the minimum;
     - `slope_deg` = `degrees(atan((max - min) / max(5, diameter_m)))`,
       where `diameter_m` is the bounding-box diagonal on geography.
   - `buildable` = `slope_deg <= 8` (read the value from
     `config/rules.yaml` if it is mounted; otherwise 8) **and** the
     centroid is not inside water.
   - Process in batches with server-side cursors. It must handle about 3
     million buildings (Hungary) in under 20 minutes on a laptop: use
     numpy, and group buildings by tile.
5. **Indexes and `ANALYZE`**, then grant select on everything to
   `terra_app`.
6. **Report** counts to stdout as JSON: buildings, buildings with a
   category, civic buildings, POIs matched, POIs unmatched, cities,
   buildings without a city, and the time per phase.

## Re-runs and stability

- Re-running with a newer extract replaces the schema atomically. Plot
  IDs stay stable because they are OSM IDs.
- **Never touch the `game` schema.** Player-owned plots keep their frozen
  geometry in `game.holdings`.

## Acceptance

- `docker compose --profile init run --rm registry-import` against
  Hungary completes. Then:
  - `select count(*) from registry.buildings` is above 2 million;
  - `select name, admin_level, tz from registry.cities where name in ('Budapest','Pilisvörösvár')` returns both, with `Europe/Budapest`;
  - Budapest's `city_id` is the city relation, not a district.
- A POI spot check: the Parliament building (`w24435121` or the current
  ID) has `kind = civic`, and a known café on Váci utca is matched with
  `category = cafe`.
- At least 80% of business POIs in Budapest have a `plot_id`.
- Spot checks: buildings in the hilly Buda Hills show a non-zero
  `slope_deg`, and some show `buildable = false`.
- A `services/registry/README.md` documents how to run it for another
  extract (e.g. a small one for CI, such as Monaco), the expected run
  time, and the disk use.

## Out of scope

Vector tiles (T06). Serving plots to clients (T11).

## Review amendments (binding; they override anything above)

- **POI → category:** read the `osm` mapping from
  `/config/businesses.yaml` (mounted read-only by T01). **Do not** keep
  your own copy of the mapping. Civic kinds use a fixed table in your
  code; document it.
- Write `registry.import_meta` keys `bbox` (`"w,s,e,n"` of the buildings'
  extent), `extract`, `built_at` and `osm_timestamp`.
