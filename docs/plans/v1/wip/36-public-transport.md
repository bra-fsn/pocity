# 36 — Public transport: timetable simulation and live overlay

**Depends on:** 06 (basemap), 18 (snapshot publishing pattern), 20
(client world source and layers hook), 22 (layers), 30 (attributions).
**Owns:** `services/transit/**` (new), `web/js/layers/transit.js` (new),
`config/transit.yaml` (new), the `transit` profile in `compose.yaml`,
the `/world/transit/` keys in
[contracts/storage.md](../../../reference/contracts/storage.md).

## Goal

Trams, buses, metros and trains move along their real routes on the map.
Everywhere a public timetable exists, vehicles follow the schedule. Where
the agency also publishes a free real-time feed, they follow the actual
positions and delays, with a small "live" badge. The city looks alive at
any zoom level where vehicles are visible, at almost no running cost.

## Background

- **GTFS (static):** routes, stops, trip shapes and timetables. Thousands
  of agencies publish it under open licences, catalogued by the
  [Mobility Database](https://mobilitydatabase.org/). Coverage is very
  good in Europe, North America and Australia, and patchier elsewhere.
- **GTFS-Realtime:** vehicle positions, trip updates (delays) and service
  alerts, as protobuf over HTTP. Available in many large cities, usually
  free, sometimes behind a free API key (for example Budapest's BKK open
  data). Far less coverage than static GTFS.
- **Costs:** the data is usually free; each feed has its own licence
  (attribution, key per application, sometimes no redistribution). Our
  cost is one small poller and CDN-cached objects. **No paid aggregator
  APIs** (local-first): fetch each agency's feed directly.

## Spec

### 1. Feed registry (`config/transit.yaml`)

One entry per feed:

```yaml
version: 1
feeds:
  - id: hu-bkk
    name: BKK (Budapest)
    static_url: https://…/budapest_gtfs.zip
    realtime:                      # optional
      vehicle_positions: https://…/VehiclePositions.pb
      trip_updates: https://…/TripUpdates.pb
      key_env: TRANSIT_KEY_HU_BKK  # secret, optional
      poll_seconds: 15
    licence: CC-BY-4.0             # SPDX id or "custom"
    licence_url: https://…
    attribution: "BKK Zrt."
    redistribute: true             # false → don't publish positions, only use delays
    bbox: [18.9, 47.35, 19.35, 47.62]
```

- `configctl validate` checks the schema; a feed without a licence entry
  is rejected.
- Start with 3–5 feeds (Budapest, one German region, Helsinki, one US
  agency); the registry grows by pull request.
- A script (`services/transit/tools/discover.py`) lists candidate feeds
  for a bbox from the Mobility Database catalogue CSV (downloaded, not an
  API), so adding a city is a reviewed config change.

### 2. Static build (`services/transit`, `make world` job)

Per feed, weekly or when the zip's ETag changes:

1. Download the zip (conditional GET), validate it (required files,
   referential integrity; skip broken trips with a warning).
2. **Snap shapes to the map:** map-match each `shapes.txt` polyline to
   our basemap's rail/tram/road geometry for that mode, so vehicles run on
   the drawn tracks. Fall back to the raw shape where matching fails
   (report the share per feed).
3. **Precompute per service day** and write to `terra-world`:
   - `transit/<feed>/routes.json`: routes (id, mode, short name, colour,
     text colour), snapped shapes as encoded polylines, stops.
   - `transit/<feed>/<yyyy-mm-dd>/<z12 x>/<z12 y>.bin`: compact trip
     segments per z12 tile: for each trip passing the tile, the shape id,
     the shape distance range in the tile and the departure/arrival
     times at the tile edges (enough for the client to interpolate any
     moment). Gzip, `immutable`, built for today and the next 6 days.
   - `transit/manifest.json`: feeds, licences, attributions, last build,
     available days (`max-age=300`, written last).
4. Size budget: Budapest should stay under ~30 MB per day across all
   tiles; measure and report.

### 3. Realtime poller (`services/transit`, profile `transit`)

- Polls only feeds with `realtime`, and **only for cities someone is
  watching**: it reads the realtime gateway's watch counts (a NATS KV
  key `transit.watch.<feed>` updated by `terra-rt`, TTL 60 s). No
  watchers, no polling.
- Every `poll_seconds` (min 10): fetch VehiclePositions and TripUpdates
  (with `If-Modified-Since`), decode the protobuf, drop stale positions
  (older than 2 minutes), and write
  `transit/<feed>/live.json` (gzip, `Cache-Control: max-age=10`):
  `[{trip_id, route_id, lat, lon, bearing, delay_s, ts}]`. If
  `redistribute: false`, publish only `{trip_id, delay_s}`.
- Backoff with jitter on errors, honour `Retry-After`, per-feed
  circuit breaker; metrics: polls, failures, vehicles, staleness.
- Budapest is about 1,000 vehicles × ~40 bytes ≈ 40 KB raw per update;
  the CDN absorbs the viewer fan-out.

### 4. Client layer (`web/js/layers/transit.js`)

- Visible from z14 (vehicles) and z12 (route lines, optional toggle in
  the layers menu).
- **Schedule mode (everywhere):** load the day's tile segments for the
  visible z12 tiles, interpolate each active trip's position along its
  snapped shape at the game's current time, and draw instanced vehicles
  (tram, bus, metro, rail, ferry) in the route colour, oriented along the
  shape. Metro and underground segments render as faint markers, not as
  vehicles on the surface.
- **Live mode (where a feed exists):** fetch `live.json` every 15 s
  while the city is in view; apply `delay_s` to scheduled trips; where a
  position is given and redistribution is allowed, ease the vehicle
  toward it (no teleports). Unknown trips appear at their live position.
  A "live" badge shows in the layer legend with the feed's attribution.
- **Time:** in real-time mode the game's clock equals real time; with
  `TICK_ACCELERATION` or the `?time=` override, schedule mode follows
  the game clock and live mode switches off.
- **Budget:** under 1 ms per frame for 2,000 vehicles on a mid-range
  laptop; LOD hides vehicles below z14.
- **Inspect:** clicking a vehicle shows the line, the direction and the
  delay (all i18n keys).

### 5. Gameplay hooks (small, in this plan)

- Avatar travel and commutes (plan 16 travel and routine stages) may use
  a real line when one connects origin and destination; the diary
  mentions it ("took tram 4; it was 3 minutes late" from the live delay
  when available).
- Rush-hour crowding near busy stops raises foot traffic for nearby
  businesses in the demand model (one factor in `config/needs.yaml` or
  `businesses.yaml`, default off until balanced).

### 6. Legal

- Each feed's attribution appears in the layer legend and on the
  attributions page (plan 30).
- Feeds that forbid redistribution never have positions published.
- The licence register in `config/transit.yaml` is the source of truth;
  `configctl validate` fails on a missing licence.

## Tests

- **Unit:** GTFS parsing and validation on a fixture feed; interpolation
  (position at time t along a shape); tile-segment encoding round trip;
  GTFS-RT decoding of a fixture protobuf; stale-position filtering.
- **Integration:** build the fixture feed to Floci and check the
  manifest is written last; run the poller against a local fixture
  server and check `live.json` and its headers; no polling without
  watchers.

## Acceptance

- After `make world`, Budapest shows trams and buses moving on the drawn
  tracks at the right times (compare 3 departures with the BKK journey
  planner), in schedule mode with the real-time feed switched off.
- With the feed key set and the city in view, vehicles follow live
  positions within 30 s of the agency's own map, and the "live" badge
  and attribution show.
- With nobody watching, the poller makes no requests (verified by its
  metrics).
- The frame budget holds with all Budapest vehicles visible.
