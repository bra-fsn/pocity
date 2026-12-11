# City engine — design and module contract

Pocket City has two render modes that share one camera, input model and
coordinate system (`web/js/coords.js`):

- **Globe mode**: the existing raised-relief Earth (`terrain.js`,
  `features.js`).
- **Vector LOD** (zoom ≥ 5.4): five tiers of OpenStreetMap vector tiles plus
  Terrarium elevation (see "LOD tiers" below) fade in over the globe, from
  borders and names at zoom 6 to the full low-poly city at zoom 15+. There is
  no on/off switch; `city.active` (zoom 13.5 / 13.2 hysteresis) only drives the
  HUD mode and picking and changes no visuals. Replaces `osm.js` (Overpass).

The goal is a presentation layer that can later sit on a server-authoritative,
multiplayer world. So the data path is split into stages with plain-data
boundaries:

```
tile source (nginx cache) ─► worker: decode + mesh ─► main: upload + render
                                   │
                                   └─► plot catalog (ids, area, slope, buildable)
game state (GameState API, local mock today, server tomorrow) ─► HUD + plot overlays
```

## Chunks

- A **chunk** is one OSM vector tile at **z14** (`CHUNK_Z = 14`), key
  `"14/x/y"` (x wrapped into `[0, 2^14)`).
- Source: OpenFreeMap (OpenMapTiles schema), proxied and cached (30 days,
  `proxy_cache_lock`, stale-on-error) by nginx at `/vt/{z}/{x}/{y}.pbf`.
  The upstream path is versioned; the version is the `$ofm_version` variable
  in nginx.conf (read it from `curl https://tiles.openfreemap.org/planet`
  and update when tiles start to 404; needs `docker compose up -d --build`).
  Upstream answers `Content-Encoding: gzip`, passed through, so
  `fetch().arrayBuffer()` yields raw protobuf (the worker also inflates a
  tile that arrives with the gzip magic but no header). Max zoom of the
  source is 14; overzoom is done by us.
- Elevation for the same chunk: Terrarium `/tiles/{z}/{x}/{y}.png` at
  **z14** (same x/y, 256×256 px, ≈ 6–10 m/px), already proxied by nginx.
- Visible chunks = those whose square overlaps the rotated screen footprint
  (orthographic camera, so this is a rectangle `2·h·aspect × 2·h/sin(pitch)` in
  dataZoom tile units, rotated by the azimuth). At most `MAX_VISIBLE` = 36
  (zoom 13.5 needs ≈ 30), nearest first; an LRU of 56 is kept in memory.
  `dataZoom` is 14 below zoom 14.5 and 15 above, so a chunk is 1 or 2 world
  units wide.
- Workers: `min(4, hardwareConcurrency - 1)` module workers; at most 2 jobs
  in flight per worker. Jobs for chunks that leave the view are cancelled
  (`{type:'cancel'}` aborts them while they are still fetching).
- Dense chunks are heavy: Tokyo/Manhattan tiles are 10–20 MB of vertex data
  and 110–200 ms of worker time; typical urban tiles 5–7 MB / 60–120 ms.

## Worker job (web/js/city/worker.js)

Input messages: `{ type: 'build', key, x, y }` and `{ type: 'cancel', key }`.
The pure CPU part lives in `build.js` (`buildChunk(x, y, tile, heights)`, no
DOM, runs under Node for tests); `worker.js` only fetches, decodes and posts.

The worker fetches the MVT and the Terrarium PNG itself
(`createImageBitmap` + `OffscreenCanvas`), decodes with the in-repo MVT
decoder (`web/js/city/mvt.js`, no dependencies), and returns
**transferable typed arrays only**.

Local chunk space: `x, z ∈ [0, 1]` across the tile (x east, z south, same
orientation as `coords.js` tile space), `y` in **metres** above sea level.
The main thread places/scales the chunk group: XZ scale `2^(dataZoom-14)`,
Y scale `verticalScale / 9000` (see coords.js), offset by view centre.

Output message:

```js
{
  type: 'chunk', key, x, y,
  layers: {            // each: { position: Float32Array (xyz), color: Uint8Array
                       //   (rgb, normalized, LINEAR colour space), uv?: Float32Array }
                       // Triangle lists, non-indexed, no normal attribute:
                       // materials use flatShading (screen-space normals).
    ground,            // 64×64 grid draped on the heightmap, coloured per triangle
                       //   from landcover/landuse/park; water carved 2.5 m below its
                       //   surface; 4 m skirts on the tile edge hide cracks
    water,             // polygons flat at the local water level + waterway ribbons.
                       //   uv = local x,z; color.r = shore factor (255 at the bank,
                       //   0 five metres in) used by the shader for shallows/foam
    roads,             // asphalt ribbons (mitred), junction discs, round caps,
                       //   plaza polygons, bridge decks/skirts/piers; tunnels skipped
    markings,          // dashed centre lines, double yellow on primary+, motorway edges
    sidewalks,         // wider pale ribbon under residential..primary roads
    buildings,         // walls + roofs. uv = (metres along the wall, metres above the
                       //   lowest ground under the footprint); roof/rooftop faces have
                       //   uv.y = -1000 (no windows)
  },
  trees: Float32Array, // stride 5: x, y(m), z, scale, variant (0 blob, 1 pine, 2 tall)
  plots: [             // building footprints = biddable land
    { id, off, len,    // ring = plotRings.subarray(off*2, (off+len)*2): local x,z pairs
      area_m2, height_m, base_m, top_m, slope_deg, buildable,
      shape,            // 'house' | 'block' | 'tower' (height class, was `kind`)
      kind,             // 'residential' | 'commercial' | 'civic' | 'mixed'
      category,         // primary business/civic category id, '' if none
      rank,             // POI rank of the primary business (lower = more important, 99 none)
      businesses,       // [{ cat, cls, sub, name }] primary first, max 6
      lon, lat, cx, cz, bbox: [x0, z0, x1, z1],
      name?, housenumber?, street? }
  ],
  plotRings: Float32Array,
  labels: [ { text, kind: 'street'|'place'|'poi', x, y, z, rank } ],
  ribbons: { boundary },    // admin 2–10 border ribbons (see "Screen-space ribbons"); labels carry cls/cap/imp
  stats: { ms, bytes, features, buildings, trees, triangles, parts, fetchMs, decodeMs, tileBytes }
}
```

The main thread turns `off/len` into `plot.ring` (a subarray) and adds
`chunkKey`.

### Rules the worker applies

- **Height draping:** every vertex samples the chunk heightmap bilinearly.
  Buildings sit on the **minimum** of the *drawn* ground under the footprint
  (exact: footprint vertices, mesh nodes inside it and edge/mesh-line crossings;
  walls go 1 m below it) and the roof is `hFinal` above the **maximum** ground
  (relief capped at 20 m), so a slope never buries the uphill side. The chunk
  returns its 65x65 ground nodes as `gh`; `city/ground.js` `groundY(gh, x, z)`
  is the one sampler for buildings, road ribbons (cut at every mesh line) and
  the crowd (`info.heightAt`).
- **Buildability:** `slope_deg = atan((max - min ground under footprint) /
  footprint diameter)`. `buildable = slope_deg <= MAX_BUILD_SLOPE_DEG (8)`
  and the footprint is not in water. Exported constants so the future server
  uses the same rule.
- **Plot id:** OpenMapTiles drops OSM way ids, so a plot id is
  `"p:" + lon.toFixed(6) + "," + lat.toFixed(6)` of the footprint centroid.
  Stable while OSM geometry is stable; the server will own ids later.
- Heights: `render_height` (default 6 m), visually exaggerated ×1.4 for
  readability; minimum 4 m. Footprints with `hide_3d` (outlines that have
  `building:part`s) are skipped. A plot is only created for footprints that
  lie entirely inside the tile (clipped buildings would be duplicated by the
  neighbouring chunk); their meshes are still drawn by both chunks.
- Roofs: raw `render_height` ≤ 12 m and a near-rectangular footprint
  (≤ 8 vertices, area / oriented-box area ≥ 0.85) get a gable (1/3) or hip
  (2/3) roof on the oriented box; smaller convex-ish footprints a pyramid;
  everything else a flat roof, with a 0.7 m parapet when taller than 12 m,
  and occasional rooftop boxes. Tall (≥ 30 m) buildings are often glass.
- Plot name/house number come from `poi`/`housenumber` points inside the
  footprint; `street` is the nearest named street within 60 m (only for
  plots that have a house number).
- Ground under water is carved so the flat water polygon is always visible,
  and the bank ring is clamped to ≤ 1.2 m above the water (sand coloured on
  lakes and sea, not rivers).

### Businesses (POI matching)

`web/js/city/poi-categories.js` (shared with the future server, no deps) maps
OpenMapTiles `poi` class/subclass to the 13 business categories of
game-design.md plus civic kinds (school, university, hospital, clinic, bank,
police, fire_station, townhall, place_of_worship, library, museum). It also
holds category colours, price multipliers (`CATEGORIES[cat].mult`,
`KIND_MULT`, `priceMultiplier(plot)`), civic jobs (`jobsOf`) and
`classifyPlot()` (kind/category rule). Street furniture maps to `null`.

`build.js` puts each POI into the plot ring containing it (64x64 uniform grid
over the footprint boxes, inflated by 8 m); a point outside every ring snaps
to the nearest footprint within `MATCH_RADIUS_M` (8 m). Kind: strong civic
POIs win (unless a clearly commercial block, >= 3 shops in commercial landuse);
shops make `commercial`, or `mixed` for a tall residential block with <= 2
shops; with no POI the landuse under the centroid plus height decide.
Civic plots cannot be bought (`status: 'public'` in game state). Stats:
`stats.poi = { total, business, matched, near, unmatched, perCat, ms }`.
Shop buildings (not civic) also get one striped awning (category colour/cream)
on their longest street-facing edge, in the `buildings` layer (detail only;
`stats.awningTris`).

## Main thread (web/js/city/chunks.js, style.js)

- Manages the pool, the LRU, `BufferGeometry` per layer from the transferred
  arrays, one group per chunk, shared materials (`style.js`).
- Group placement: position `(x·s − cx, 0, y·s − cy)` wrapped around the world,
  scale `(s, verticalScale/9000, s)` with `s = 2^(dataZoom−14)`.
- Materials: Lambert + vertex colours + `flatShading`. Buildings add
  procedural window rows from `uv` in a patched fragment shader (denser bands
  for glass towers, a few warm windows, faded out when sub-pixel). Water is a
  `ShaderMaterial` (animated tint, shallow rim and foam from `color.r`,
  opacity 0.9). Trees: one `InstancedMesh` per variant per chunk (instance
  scale `(s/K, s, s/K)`, K = metres per local unit).
  The missing normal attribute makes three's shadow code produce NaN, so
  every material patches the normal-offset term out (`patchShadowNormal`).
- Lighting: main.js's hemisphere + sun + fill; the sun (passed to
  `createCity`) gets a 2048 PCFSoft shadow map that follows the view target
  and scales with `orthoSize`, enabled from zoom 14.1. ACES tone mapping,
  exposure 1.3, light distance fog (all only while city mode is active).
  Lane marks, sidewalks and trees are hidden below zoom 14.6.
- Day and night: `city/sun.js` holds the solar maths (`subsolarPoint`,
  `solarElevation`, twilight band +2 to -12 degrees, `NIGHT` look constants).
  Zoomed out, `city/daynight.js` multiplies the screen by a moonlit tint per
  pixel from the sun elevation at the ground lon/lat (same inverse projection
  as the cloud overlay, which applies the tint to itself too). The strength is
  `1 - city.lightBlend`, so it hands over to the per-view city lights over
  zoom 12.6 to 14 with no snap. Tint tuning: `NIGHT_TINT` in daynight.js.
- Window lights ("occupancy x darkness", `city/occupancy.js`): a window is lit
  when `hash(window) < P(class, local time, day) x darkness x propensity`. The
  hash is fixed per window and the propensity (0.75 - 1.25) per building, so
  windows switch off one at a time as P falls, with no flicker.
  - Class (8 ids, packed with the propensity into the `aLit` attribute as
    `class + 0.02 + 0.96 r`): OpenMapTiles `building` carries no use, so build.js
    guesses from the landuse raster and height (commercial = office if >= 15 m
    else retail; industrial; institution = school; residential default; no
    landuse: >= 60 m office, 25 - 60 m half office), then the POI pass refines it
    per plot (hotel, hospital/police/fire = round-the-clock care, school/
    university/worship/library/museum, bank/clinic/town hall = office, any other
    business = retail, shop-with-flats = residential). About 12% of industrial
    sites are 24 h. No mapbuild change, so no tile rebuild is needed; chunks
    cached by older builds read as residential with the old random propensity.
  - Curves: `CURVES` in occupancy.js, piecewise points `[hour, share lit once
    dark]` over a day cycle that runs 4h to 28h (so after-midnight hours belong
    to the evening before), eased between points, evaluated at fractional
    minutes. Day keys `weekday` (Mon - Thu), `fri`, `sat`, `sun`, `weekend`.
    Shapes follow time-use surveys (American Time Use Survey / HETUS share of
    people awake at home: about 70% at 21h, halved by 23h, minimum 2 - 4h, a
    6 - 7h morning bump), badge-based office occupancy (ramp 7 - 9h, plateau to
    16h, 5% at weekends) and shop opening hours. Friday and Saturday residential
    evenings run an hour later; weekend mornings wake about 1.5 h later.
  - Darkness: `darkness(elevation)` is 0 above +2 degrees and 1 below -4 (`DARK`),
    so lights come on at the local dusk, not at a fixed hour. Daytime windows
    keep the old look (uNight is 0, lit and unlit look alike).
  - Local time: no timezone table on the client. `localMs` = UTC + longitude/15 h
    (mean solar time, continuous so nothing seams while panning) + a 1 h DST
    guess: north of 23.5 degrees N in the Americas (lon -130..-52, about 12 Mar -
    1 Nov) and Europe (lon -12..32, last Sun Mar - last Sun Oct, approximated by
    day of year), south of 23.5 S in AU/NZ (lon 138..180, 6 Oct - 5 Apr). Off by
    up to about an hour in wide zones (Spain, western China).
  - GPU: `occupancyAll()` fills the `uOcc[8]` uniform (P x darkness per class)
    from `applySun` in chunks.js, at most once per game minute (or when the view
    moves a degree). No per-vertex CPU work per frame.
  - Tuning: `CURVES`, `DARK`, `PROPENSITY`, `DST` and the class rules in
    occupancy.js. Test: `node --test web/js/city/occupancy.test.mjs`.
- The camera depth range is tightened to `120 ± (5·h + 3)` in city mode
  (local units are tiny, so the default 0.1–4000 range z-fights).
- Terrain handover: see "LOD tiers". `city.terrainDrop` sinks the fine globe
  tiles under the tier ground and hides the coarse world underlay;
  `features.update` hides rivers/lakes/graticule/labels (`state.cityActive =
  city.lodGround`).
- Relief: one monotone curve in coords.js (`exaggeration`), no blend zone.
- Picking: `city.pickRay(ray)` tests a world-space ray against the plot
  prisms (so clicking a roof works, not just the ground under it);
  `city.pick(lon, lat)` is the ground-point version.
- Plot highlights: `setPlotState` / `setSelected` mark chunks dirty; the
  overlay (translucent tinted prism + outline) is rebuilt per chunk only for
  plots that have a non-free state or are selected.
- Labels: pooled canvas sprites (≤ 40), screen-space de-overlap, ranked,
  faded by zoom (streets ≥ 15, POIs ≥ 16).
- Badges (`badges.js`): category icons (canvas atlas, drawn in code) as one
  instanced screen-sized quad mesh above plots with a `category`. From zoom 15.3
  (faded to 15.7), best POI rank first, <= 150, screen-space overlap skipped;
  recomputed when the camera/chunk set changes.
- On-demand rendering: main.js renders only when the camera, canvas size,
  terrain/feature state or `city.takeDirty(now)` changed (chunk arrival, plot
  state, water animation throttled to ~30 fps while water is in view).

Public API (used by main.js):

```js
const city = createCity({ renderer, scene, camera, terrain, sun })
city.update(frame)         // per frame, after updateCamera; frame = main's
                           //   frameState(): lon, lat, zoom, dataZoom, aspect,
                           //   orthoSize, verticalScale, cx, cy, azimuth, canvasHeight
city.active                // HUD flag only (zoom 13.5 enter / 13.2 leave), no visual effect
city.lodActive / lodGround // tiers drawn (zoom ≥ 5.4) / ground tiers own the surface (≥ 9.45)
city.terrainDrop           // metres to sink globe terrain (0 when inactive)
city.pickRay(ray)          // THREE.Ray (world) -> plot | null   (used for clicks)
city.pick(lon, lat)        // -> plot | null
city.plotById(id)
city.setPlotState(id, st)  // st: 'free'|'bid'|'owned'|'built'|'rival'
                           //   free/built draw nothing; bid yellow, owned blue, rival red
city.setSelected(id|'')    // orange outline for the selected plot
city.onPlotsChanged(cb)    // cb(plots, chunkKey) when a chunk arrives
city.takeDirty(now)        // true if a re-render is needed
city.loaded / city.busy    // chunks in memory / jobs pending
city.stats()               // { chunks, loading, triangles, plots, jobs, avgBuildMs, avgBytes }
```

Wiring the game layer: keep `plotStatus` in main.js as the stand-in, replace
it with `game.getPlot/bid/build`, and call `city.setPlotState(id, status)`
from `game.subscribe()` and from `city.onPlotsChanged` (to colour plots of
chunks that arrive later). `window.pocity` exposes `{ city, scene, camera,
renderer, terrain, view }` for the console.


## LOD tiers (round 3)

All tiers share one worker pool, one `chunks` map (key `"z/x/y"`), one LRU and
the same `fade`/dissolve machinery in `chunks.js`. Coarse tiers are built by
`web/js/city/tiers.js` (`buildTier`, pure CPU, also runs under Node); z14 still
uses `build.js`. The worker takes `{type:'build', key, z, x, y, detail}`;
`z` picks the path. Each tier also fetches the Terrarium tile of the same
z/x/y, so tier geometry is draped on the same relief `terrain.js` shows.

| tier | tile z | requested for view zoom | content |
|------|--------|-------------------------|---------|
| z6   | 6  | 5.4 – 7.7 (+1.2 kept as fallback) | admin 2/4 borders, country/state/city/town names (no ground) |
| z8   | 8  | 7.2 – 9.8 | same, finer (no ground) |
| z10  | 10 | 9.1 – 11.8 | ground (hypsometric ramp + landcover/landuse tint), water, rivers, motorway/trunk/primary ribbons, borders admin 2-8, names down to villages |
| z12  | 12 | 11.0 – 14.0 | as z10 plus secondary/tertiary roads, borders to admin 10, suburb/hamlet names |
| z14  | 14 | 13.1 and up | the full chunk (lite below 14.8, detail above), unchanged except as noted |

Why tile zoom ≈ view zoom + 1 at most: the footprint is ≈ 3.3·2^(z−Z) × 3.6·2^(z−Z)
tiles, so a tier stays below ~60 tiles. z6/z8 are overlay-only because
ground at that range would need 100+ tiles.

### Which boundary levels exist at which tile zoom (OpenFreeMap, probed over
Budapest, Paris, Vienna, SF, Monaco, NYC)

- z4–z8: admin 2 and 4 only (country, state); SF/NYC also have `admin_level`
  undefined lines (coast, ignored).
- z9–z10: + admin 6 (county; this is Budapest's city limit, also Paris dept).
- z11: + admin 7 and **admin 8 (municipality)**; z11–z12 carry 8 consistently.
- z12+: + admin 9/10 (districts). z13/z14 keep 8/9/10.

So municipal limits do not exist below z11. The z10 tier fetches the four z11
children of every tile for the `boundary` layer only (admin 7/8), and draws
admin 8 from zoom 10.6. Between 5.4 and 9.1 only admin 2/4 lines exist (plus
names); the Budapest limit (admin 6) appears at 9.1–9.3. This is a data limit,
not a render limit; filling the gap would need extra tile fetches or another
source.

### Streaming and swaps (no popping)

- Tier weight `w = smoothstep((Z − lo) / 0.7)`. Every mesh is drawn with a
  **dissolve** (screen-door) fade, `uFade = w × arrival fade`, written in
  `mesh.onBeforeRender` into the shared material (opaque, depth-correct, no
  sorting). Border ribbons use real alpha instead.
- A new tile fades in over 220 ms. A z14 chunk rebuilt for detail keeps the
  old one underneath (`rec.under`) until the new one has faded in.
- A coarse tile is hidden only when **every finer tile that covers it in the
  current view is loaded, fully faded and its tier weight is 1**
  (`covered` set in `update`). Otherwise it stays visible underneath. Coarser
  tiers are requested up to 1.2 zoom levels above their own range for this.
- z14 buildings dissolve over zoom 13.3 – 14.4 and the rest of the chunk over
  13.1 – 13.8, onto the z12 ground beneath. Coarse ground sits 0.15 cell
  below the next finer tier (`rec.yo`) so the finer one wins the depth test.
- Globe terrain sinks (`city.terrainDrop`, 24 m + half a terrain cell,
  ramped over zoom 9.0 – 9.6) so the tier ground is the visible surface.
  Natural Earth overlays hide once `city.lodGround` (zoom ≥ 9.45).

### Continuous parameters

`update()` derives everything from the zoom, nothing flips: lights lerp from
the globe values captured at construction to the city values over 12.6 – 14.0;
fog near/far pushed away at low zoom (fog ramp 12 – 14); shadow intensity
ramps over 13.7 – 14.5 (`castShadow` only while > 0); camera depth slab is
tight from 5.4 up. `coords.js` `exaggeration()` is one monotone curve: the old
globe relief and 1.35× street scale joined by a smooth maximum (the old blend
dipped to ≈ 0.5× near zoom 13 and read "Relief ×0.7" before climbing to 1.35×).
Relief reads ×20 at zoom 6, ×7.9 at 8, ×3 at 10, ×1.4 from 12 on.

### Screen-space ribbons (roads, rivers, borders)

Lines are not meshed with a fixed width. A polyline of n points becomes 2n
vertices carrying prev/next points; the vertex shader (`style.js`,
`RIBBON_VERT`) widens it in pixels with a mitre: width = max(metres / (m per
px), min px). Roads keep alphaToCoverage edges. Borders are `ShaderMaterial`
ribbons: white core, coloured halo (2 pink, 4 violet, 6 orange, 7/8 blue,
9/10 yellow), dashed for 7/9/10, level visibility by zoom (6: 8.7, 8: 10.6,
7: 11.6, 9/10: 11.9). They get a depth bias of a few pixels plus a share of
the ground mesh cell, so they are not buried in decimated terrain. z14 chunks
draw their own admin 2–10 borders the same way (`boundaryRibbons`).

### Labels

One pooled sprite system over all tiers, de-duplicated by name and class
(finest tier wins), collision in screen space, priority by `imp`
(importance from class, `rank`, `capital`: capitals first, then cities, then
country/region names, towns, villages, districts last). Appearance zoom grows
with importance: capitals ≈ 5.8, big cities ≈ 7, towns ≈ 10, villages ≈ 11,
districts only from 13 (suburb) / 13.5 (quarter, neighbourhood, hamlet).
Hierarchy: capital 36 px with a gold star badge, city 31 px (blue dot when
big), town 25 px, village 21 px, all bold white with a dark outline;
districts 17 px, medium weight, slate blue upper-case letter-spaced on a light
outline; country and region names are light, spaced capitals. The plate
nearest to the view centre names the city (HUD `setCity`) and is drawn 18 %
larger.

### Budget

Resident tiles: z14 56, other tiers 120 each, plus 480 MB of geometry in one
LRU (tiles wanted this frame are never evicted). At most 30 z14 chunks and 64
tiles of every other tier are requested. Per frame at most about two z14
chunks (0.35 per coarse tile) are uploaded. `window.pocity.stats()` has
per-tier tile counts, MB and mean build time; `city.debugTiles()` lists tile
state.

## Camera pitch

The camera elevation (`view.pitch`, default the isometric 35.26 deg) runs from
25 deg (oblique) to 80 deg (near top-down); the lower bound eases from the
default at zoom <= 7 to 25 deg at zoom >= 11 (`city/view.js`). Shift + vertical
drag, two-finger vertical drag, Shift + Up/Down/PageUp/PageDown or PageUp/PageDown
change it; double-click the compass, Home or 0 resets it. `frame.pitch` feeds the
ground projection of `daynight.js`/`fx.js`, chunk selection (`h/sin(pitch)`),
shadow and fog (fog pulled in at flat pitch). Hash: `#@lon,lat,zoom[,tilt,bearing]`.

## Dev loop

`docker-compose.yml` bind-mounts `web/` read-only, so edits to JS/CSS/HTML
show up on reload. three.js and the Natural Earth data live outside the mount
(`/usr/share/nginx/vendor`, `/usr/share/nginx/data`, served at `/js/vendor/`
and `/data/`). `nginx.conf` changes need `docker compose up -d --build`.

## Game state (web/js/game/state.js)

A `GameState` object with an async, server-shaped API. Today it is backed by
`localStorage` and a fake clock; later it is a WebSocket client. Nothing else
touches storage.

```js
const game = createGameState()
game.player                      // { name, coins, level, xp }
await game.getPlot(id)           // { id, status, owner?, topBid?, minBid }
await game.bid(id, amount)       // -> { ok, plot, error? }
await game.build(id, kind)       // owned → built
game.subscribe(cb)               // cb({ type, plot|player }) on any change
```

Price model (placeholder): `minBid = round(area_m2 * 12 * cityFactor)`.
A bid that is ≥ minBid wins after a short simulated auction (a few seconds,
with a chance of a fake rival outbid) so the UI flow can be designed now.

## HUD (web/js/game/hud.js, index.html, app.css)

Game-style overlay: chunky rounded panels, bold rounded font, icon buttons.

- Top-left: player badge (level, name, xp bar). Top-centre/right: coins,
  owned plots, current city name, clock. Top-right: settings/map buttons.
- Bottom: tool bar (Inspect, Bid, Build, Zones, Nature, Demolish — only
  Inspect/Bid/Build active for now).
- Plot card when a plot is selected: business name + category ("Café · NPC-run")
  or address/kind label, other businesses in the building, area, slope, status,
  price, bid controls ("Buy business" on shops; civic buildings show "Public"
  and "Workplace for: ..."). New strings go through `web/js/i18n.js` `t(key, params)` (en + hu).
- Toasts for events (outbid, won plot).
- Globe-mode readout (coords/elevation/relief) and Place selector stay, but
  restyled to match.

## Round 2 changes

- HUD wired in main.js (`game/state.js`, `game/hud.js`); the temporary plot map is gone. Plot tints are re-applied from the game state as chunks arrive (`hud.syncPlots`).
- Level of detail: chunks are built with `detail: false` below zoom 14.8 (no markings, sidewalks, trees, parapets, roof boxes, pitched roofs, tiny buildings) and rebuilt with detail when the view zooms in. `MAX_VISIBLE` is 30.
- City lights, no tone mapping (`NoToneMapping`), bright palette, pill street labels (≤ 10 streets, ≤ 3 places, ≤ 4 POIs).
- `city.takeDirty(now, animate)` returns 0/1/2; water animates only for 8 s after the last change, so idle renders nothing. `window.pocity.stats()` reports `renders` and `rendersLast2s`.
- `buildChunk` zeroes and logs non-finite triangles per layer (`city build: … non-finite triangles in layer X (chunk …)`).
