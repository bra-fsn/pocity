# Contract: object storage (S3)

**Locally:** [Floci](https://www.floci.io/) S3 at `http://floci:4566` (the
compose service is `floci`), region `eu-central-1`, with credentials
`test`/`test` and **path-style** addressing. **In production:** any
S3-compatible store (R2). Code reads these variables and never hard-codes
an endpoint:

```
S3_ENDPOINT=http://floci:4566
S3_REGION=eu-central-1
S3_ACCESS_KEY_ID=test
S3_SECRET_ACCESS_KEY=test
S3_FORCE_PATH_STYLE=true
S3_BUCKET_WORLD=terra-world        # public-read content, served through the edge
S3_BUCKET_PRIVATE=terra-private    # never served publicly
```

T01's `s3-init` job creates both buckets.

## Public bucket `terra-world`

The nginx edge serves it at **`/world/…`**, proxying to
`${S3_ENDPOINT}/${S3_BUCKET_WORLD}/…`, with HTTP range requests passed
through (PMTiles needs them).

| Key | Writer | Content | Cache-Control |
|---|---|---|---|
| `tiles/basemap-<sha256[:16]>.pmtiles` | T06 | OpenMapTiles-schema vector tiles z0–14 for the configured extract (Planetiler). The key is content-addressed and never overwritten; a rebuild writes a new key. | `public, max-age=31536000, immutable` |
| `tiles/manifest.json` | T06 | `{"extract":"hungary","built_at":"…","bbox":[w,s,e,n],"basemap":{"minzoom":0,"maxzoom":14,"bytes":n,"sha256":"…","key":"tiles/basemap-<sha16>.pmtiles"},"terrain":{…}}`. Written last. Clients read the archive key from `basemap.key` (a manifest without it means the legacy fixed key `tiles/basemap.pmtiles`). | `max-age=300` |
| `wx/latest.json` | T08 | Weather manifest ([weather.md](../../explanation/weather.md)) | `max-age=300` |
| `wx/<cycle>/<valid>/a.png`, `b.png` | T08 | Weather frames | `public, max-age=31536000, immutable` |
| `snap/index.json` | T18 | `{"hour":"…","cities":[{"city_id", "name", "members", "lon", "lat", "updated_hour"}]}` | `max-age=60` |
| `snap/city/<city_id>.json` | T18 | Public city snapshot: `{city_id, hour, rules, members, council, metrics: CityMetrics, events_24h:[…]}` | `max-age=60` |
| `snap/tiles/14/<x>/<y>.json` | T18 | Per-z14-tile layer data for the map: `{"hour":…, "plots":{"<plot_id>":{"s":"owned"\|"bankrupt"\|"landmark","o":"<display_name>"?,"oid":"<account_id>"?,"b":"<category>"?,"r":<rent_per_day>?,"v":<vacant 0/1>?,"fs":<fire_sale_price>?,"c":[lon,lat],"g":[[lon,lat],…],"h":<height_m>?}}, "rentals":{"count":n,"min":…,"max":…}}`. Each plot carries its centroid `c` and simplified outer ring `g` (about 1 m tolerance, at most 64 points), so layers can draw overlays without plot IDs in the vector tiles. It contains only plots with game rows, plus a computed NPC vacancy summary. A tile with no game rows gets no file (the client treats a 404 as empty) | `max-age=60` |

**Elevation** is not stored in the bucket. `/world/terrain/{z}/{x}/{y}.png`
(z0–14, whole planet) is a **read-through cache** in front of the AWS Open
Data Terrarium tiles (`elevation-tiles-prod/terrarium`: public, keyless,
not rate-limited). Locally the edge nginx caches them on disk; in
production the CDN does. The response gets
`Cache-Control: public, max-age=2592000`.

The edge exposes `/world/` read-only: only GET and HEAD, no query string
(so no bucket listing), and no key ending in `/`. Writers use S3 directly.

## World scope

The game covers **the whole planet**. The `OSM_EXTRACT_URL` (e.g.
Hungary) only keeps the **local laptop build** small. Every pipeline
(T05 registry, T06 basemap) must work unchanged with the planet file in
production; only the machine size and the run time differ. No code may
assume the extract's bbox. Outside the built area the client still
renders the globe and terrain; city detail appears wherever the basemap
covers.

## Private bucket `terra-private`

| Prefix | Writer | Content |
|---|---|---|
| `reality/raw/<source>/<date>/…` | T07 | Raw downloaded datasets (CSV/JSON), kept for reproducibility |
| `config/bundles/<version>.json` | T04 (configctl) | An archive of every published bundle |
| `backups/…` | ops (later) | Database backups and WAL |

### Admin additions (T25)

- **Private bucket `terra-obs`** (created by T01's `s3-init`): Mimir
  blocks under `mimir/`, Loki chunks and index under `loki/`. This is the
  only persistent storage of the observability stack.
- `terra-private/audit/YYYY/MM/DD.jsonl` holds a daily mirror of
  `game.admin_audit`.
