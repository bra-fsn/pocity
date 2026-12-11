# Weather pipeline: local, precalculated, free

Real weather for the whole planet, with **no API calls, no keys, no rate
limits and no per-viewer cost**. A small batch job turns open
numerical-weather-model output into static textures. Every client reads
the same files.

## Source

- **NOAA GFS 0.25°**: public domain, global, from the AWS Open Data bucket
  `s3://noaa-gfs-bdp-pds`. It is reachable over HTTPS anonymously, with no
  account and no egress charge to us.
- **Runs:** four cycles a day (00, 06, 12, 18 UTC). Each is available
  about 3.5–5 h after the cycle time, with **hourly forecast steps** out to
  120 h.
- **Only what we need.** Each GRIB2 file comes with an `.idx` index, so we
  fetch just the variables we need with HTTP byte ranges: a few MB per
  step instead of about 500 MB.

| GRIB2 variable | Level | Use |
|---|---|---|
| `TCDC` | entire atmosphere | cloud cover %, cloud shadows, overcast light |
| `PRATE` | surface | precipitation rate, for rain and snow intensity |
| `CRAIN`, `CSNOW`, `CFRZR`, `CICEP` | surface | precipitation type |
| `TMP` | 2 m above ground | temperature: HUD, snow cover, avatar behaviour |
| `UGRD`, `VGRD` | 10 m above ground | wind: trees, water, cloud drift direction |
| `VIS` | surface | fog and haze |
| `CAPE` | surface | thunderstorm likelihood, combined with precipitation, for lightning |

- **Optional higher resolution for Europe:** DWD **ICON-EU** (about 7 km)
  from `opendata.dwd.de`. It is free with no key, ingested by the same job
  and blended over GFS inside its domain.

## Bake job (`services/weather`)

A container that loops every 30 minutes and does nothing if there is no
new cycle. In that loop it also subscribes to NATS `admin.weather.run`
and starts one bake as soon as a message arrives. `WX_OUTPUT=s3` (the
compose default) writes to object storage; `WX_OUTPUT=dir` keeps a local
directory for offline debugging.

1. **Find the newest complete GFS cycle.** All the forecast hours we need
   must exist.
2. **Fetch** forecast steps **f000–f024** for the selected variables, using
   byte ranges driven by the `.idx` files. There are about 25 steps of a
   few MB each, fetched with bounded concurrency and retries.
3. **Decode** the GRIB2 with **ecCodes**, the standard ECMWF library (the
   `eccodes` Python bindings and numpy).
4. **Pack** each forecast hour into **two RGBA PNGs**, 1440×721
   (0.25° equirectangular, lon −180..180, lat 90..−90):

   **`a.png`**

   | Channel | Content | Scale |
   |---|---|---|
   | R | cloud cover | 0–100% → 0–255 |
   | G | precipitation rate | log scale, 0 → 0, 50 mm/h → 255 |
   | B | temperature | −50…+50 °C → 0–255 |
   | A | visibility | log scale `255 * ln(1 + v/50) / ln(1 + 25000/50)`, 0–25 km (about 10 m steps in fog) |

   **`b.png`**

   | Channel | Content | Scale |
   |---|---|---|
   | R, G | wind u and v | −40…+40 m/s → 0–255 |
   | B | precipitation type | enum: 0 none, 1 rain, 2 snow, 3 freezing rain or ice |
   | A | thunder likelihood | 0–255 |

   Each file is about 1–3 MB lossless. Exact encodings live in a shared
   `web/js/weather/codec.js`, so the client and job never disagree.
5. **Write the files** to object storage as
   `wx/<cycle>/<valid-time>/a.png` and `b.png` (served at
   `/world/wx/<cycle>/<valid-time>/…`), then write the manifest
   `wx/latest.json` **last**, only after every frame upload has succeeded:
   ```json
   { "cycle": "2026-12-10T06Z", "steps": ["2026-12-10T06Z", "...", "2026-12-11T06Z"],
     "grid": { "w": 1440, "h": 721, "lon0": -180, "lat0": 90, "res": 0.25 } }
   ```
6. **Keep the last 2 cycles** and delete older cycle prefixes
   (`list_objects_v2` on `wx/` with a delimiter). The budget is about
   300 MB.

If a cycle fails, the old manifest stays live. Clients keep using the
newest step that is not in the past. Weather is never missing, only
older.

## Serving

Frames live in object storage, in the public world bucket (`S3_BUCKET_WORLD`,
`terra-world` locally). The edge serves that bucket at `/world/…`:

| Object key | URL | Cache-Control |
|---|---|---|
| `wx/<cycle>/<valid>/a.png`, `b.png` | `/world/wx/<cycle>/<valid>/a.png` | `public, max-age=31536000, immutable` |
| `wx/latest.json` | `/world/wx/latest.json` | `max-age=300` |

- `WX_OUTPUT=s3` uploads with boto3 using the `S3_*` variables. Frames are
  `Content-Type: image/png`. `latest.json` is written **last**, and only
  after every frame upload has succeeded, so a failed bake leaves the
  previous manifest in place.
- `WX_OUTPUT=dir` writes the same relative layout under `--out` / `WX_OUT`
  for offline debugging. The manifest is still published last.
- After a successful bake, cycle prefixes older than the newest two are
  deleted.
- A CDN in front makes it cost static-hosting money at any scale.
- **Per-viewer traffic:** one manifest, plus two frames (a few MB) per
  hour of play.

## Client

- `web/js/weather/` loads `/world/wx/latest.json` and the **two frames that bracket
  now** (`/world/wx/<cycle>/<valid>/a.png` and `b.png`), then decodes them
  once into typed arrays (via `OffscreenCanvas` or `createImageBitmap`).
- `sample(lon, lat, t)` does a bilinear sample in space and a linear blend
  between the two hours in time. It returns
  `{ cloud, precip, type, tempC, wind:{u,v}, vis, thunder }`.
- **Renderer** (city mode), from the view-centre sample:
  - rain and snow particles near the camera;
  - wet, glossy roads;
  - snow cover on roofs and ground, building up over hours when
    `tempC < 0` and it is snowing;
  - cloud shadows: a scrolling noise texture moving with the wind,
    covering an area set by `cloud`;
  - overcast light and fog, from `cloud` and `vis`;
  - wind sway on trees, and lightning when `thunder` is high.
- **Zoomed out:** the frame is uploaded as a GPU texture and drawn as a
  stylised cloud and precipitation layer over the regional and globe
  tiers.
- **HUD:** an icon plus the temperature for the view centre, in the
  viewer's locale and units.
- **Game:** the engine samples the same frames when computing avatar
  routines and demand shifts by category. Clients and server use
  identical data.

## Limits and notes

- **0.25° is about 25 km.** That is fine for "is it raining in this city",
  but not for street-level showers. Visual noise breaks up uniform rain.
  ICON-EU improves Europe.
- GFS precipitation is a model forecast, not radar. It is close enough to
  reality for a game, and honest: the HUD can say "forecast".
- **Attribution:** "Weather: NOAA GFS", plus "DWD ICON" if used.

---

# Local-first data policy

Prefer data we **download and host ourselves** over per-request APIs. No
rate limits, no keys per user, no metered billing, and the game keeps
working if a provider changes terms.

| Need | Today (prototype) | Local route |
|---|---|---|
| Vector map tiles | OpenFreeMap public tiles via nginx cache | Self-host: OpenFreeMap's downloadable planet build, or our own **Planetiler** run from the OSM planet file (one machine, a few hours), served as static tiles |
| Elevation | AWS Terrarium tiles via nginx cache | Mirror the Terrarium tile set (AWS Open Data) for the zooms we use, or build from Copernicus GLO-30 DEM |
| Plot registry | none yet | Own import from the OSM planet file (osm2pgsql or a custom importer) |
| Geocoding / search | public Photon (prototype) | Self-hosted **Photon** |
| Weather | none yet | **GFS bake job** (this document), plus ICON-EU |
| Economy data | none yet | Bulk downloads (World Bank, IMF WEO, ILOSTAT, Eurostat CSV/SDMX) on a schedule into the reality service |
| Hazards | none yet | Polled public feeds (GDACS, USGS, EONET, FIRMS). These are feeds, not per-user calls; one poller for everyone |

## Implementation notes (what differed from the plan)

Verified against the real files (cycle 2026-12-09T18Z):

- **`.idx` lines** look like `581:404542370:d=2026120918:TMP:2 m above ground:3 hour fcst:`. Match the variable **and the exact level string**: `TMP:2 mb` and `UGRD:10 mb` also exist and collide with a prefix match. f000 uses `anl` instead of `N hour fcst`; `0-N hour ave fcst` / `acc` duplicates of PRATE, TCDC and the C* flags exist and are skipped (we want the instantaneous field). The byte range is `offset .. next line's offset - 1`; adjacent wanted messages are coalesced into one request (the four C* flags are adjacent).
- Levels used: `TCDC:entire atmosphere`, `PRATE:surface`, `CRAIN/CSNOW/CFRZR/CICEP:surface`, `TMP:2 m above ground`, `UGRD/VGRD:10 m above ground`, `VIS:surface`, `CAPE:surface`.
- **Grid:** 1440 x 721, `jScansPositively=0` (lat 90 to -90 already), longitudes 0..359.75, so the job rolls by 720 columns. Frames hold lon -180..179.75: **1440 columns, no duplicated 180 column**; the client wraps x. ecCodes keys are `longitudeOfFirstGridPointInDegrees` (not `...FirstPointInDegrees`); `missingValue` is 9999.
- **Units:** PRATE kg/m2/s x 3600 = mm/h; TMP is K; VIS in m (GFS VIS reaches ~24 km and drops to a few tens of metres in snow/fog; the old linear 0-20 km byte rounded anything under 39 m to exactly 0); TCDC in %.
- **Precipitation log scale:** `255 * ln(1 + p/0.1) / ln(1 + 50/0.1)`, values under 0.02 mm/h are 0.
- **Type:** from the flags (freezing/ice pellets > snow > rain); if precipitation exists but no flag is set, it falls back to temperature (< 0.5 C is snow). The client does not interpolate the enum: it takes the neighbour vote weighted by precipitation.
- **Thunder:** `clamp(CAPE / 1500) * clamp(precip / 1 mm/h)`.
- **PNG decoding in the client is a small own reader** (`DecompressionStream` + unfilter), not canvas/`createImageBitmap`: canvas premultiplies alpha, which destroys R, G and B wherever visibility (the A channel) is low.
- **Size and cost, 25 steps:** about 143 MB downloaded (199 range requests, 4 at a time), about 59 s, 68.7 MB of PNG (a.png 1.65 MB, b.png 1.12 MB per hour). Two cycles are about 140 MB on disk.
- **Serving:** frames and `latest.json` are objects in `terra-world` under `wx/`, served by the edge at `/world/wx/`. Frames are `immutable`; `latest.json` is 5 min. The manifest also carries `generated`. `WX_OUTPUT=dir` still writes a local directory for offline debugging.
- **Not done yet:** ICON-EU blending; snow cover that accumulates over real hours (the renderer eases toward the current sample: snowing, or frost after snow weather); night/day icons; the `?wx=` override forces only the point sample, the zoomed-out overlay always shows the real frames.
- **Client files:** `web/js/weather/{codec,weather,uniforms,fx}.js`. Debug: `?wx=rain|snow|storm|fog|clear`. Low effects: `localStorage["pocity.lowfx"]="1"` or the settings popover.
