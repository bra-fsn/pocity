# 20 — Client: PMTiles world source, server picking, real day and night, layer hook

**Wave:** 3.
**Depends on:** T06 (PMTiles in storage) and T19's interfaces (code
against [contracts/client.md](../../../reference/contracts/client.md)).

**Owns:**
- `web/js/city/**` (`chunks.js`, `worker.js`, `build.js`, `tiers.js`,
  `style.js`, …);
- `web/js/main.js`, `web/js/terrain.js`, `web/js/coords.js`;
- `web/js/vendor/pmtiles.js`;
- new: `web/js/city/sun.js` and `web/js/city/source.js`;
- the stub `web/js/layers/index.js` (T22 fills it).

## Goal

1. **Read our own map data:** the client loads vector and terrain tiles
   from the PMTiles archives in object storage
   (`/world/tiles/*.pmtiles`), not from the third-party proxies.
2. **Picking comes from the server:** clicking a building resolves to a
   stable OSM plot ID through the API, and opens T19's plot card.
3. **Real day and night:** the sun's position and light colour come from
   real UTC time and the view location; night shows lit windows and
   street lights.
4. **A layer hook** for T22's map overlays.

## Read first

- [docs/explanation/city-engine.md](../../../explanation/city-engine.md): the current renderer;
- [contracts/client.md](../../../reference/contracts/client.md): the hook signature is
  fixed;
- [contracts/storage.md](../../../reference/contracts/storage.md): the PMTiles keys;
- `web/js/city/worker.js` and `chunks.js`, `web/js/terrain.js`, and
  `web/js/main.js`.

## Spec

1. **PMTiles source** (`source.js`), loaded both in the worker and on
   the main thread.
   - Vendor the `pmtiles` JS library (ES module build, pinned version)
     into `web/js/vendor/pmtiles.js`. The library reads tiles with HTTP
     range requests.
   - Expose `getVectorTile(z, x, y)` (from `basemap.pmtiles`) and
     `getTerrainTile(z, x, y)` (from `/world/terrain/{z}/{x}/{y}.png`, the
     global read-through cache, which needs no PMTiles), each
     returning the raw bytes, decompressed.
   - Read `tiles/manifest.json` once. **Fallback:** if the archive is
     missing (404), or a tile is outside the manifest bbox, use the
     legacy `/vt/` and `/tiles/` proxy URLs. This keeps the rest of the
     world browsable while only Hungary is built locally. Log the switch
     once.
   - Replace every direct `fetch('/vt/…')` and `fetch('/tiles/…')` in
     `worker.js`, `terrain.js` **and `chunks.js`** (there is one at about
     line 643) with these functions. Keep the in-memory
     caches.
2. **Picking.**
   - `main.js` on click (no drag): find the ground or building hit point
     as today, then `api.plotAt(lon, lat)`.
     - On success, call `hud.showPlot(plot)` and highlight the footprint
       returned by the hit test.
     - On 404, call `hud.hidePlot()`.
   - Keep the local building highlight for instant feedback, while the
     API call is in flight.
   - Remove the client-side plot catalogue and the business matching UI
     that are no longer authoritative. **Keep the badges and awnings:**
     they are rendering only.
   - `hud.onSelectPlotId(id)`: call `api.plot(id)`, fly to the centroid,
     then `showPlot`.
3. **Real day and night** (`sun.js`).
   - Use a standard NOAA solar position algorithm (azimuth and
     elevation from UTC time and lon/lat; implement it, about 60 lines).
   - Drive the sun light's direction, intensity and colour, and the
     hemisphere colours: warm at low elevation, dark blue at night.
   - **Night** (elevation below −4°):
     - building window emission on, using the existing window shader:
       add a `uNight` uniform with a per-building random lit-window
       fraction;
     - streetlights as cheap additive points along major roads, only at
       zoom ≥ 15;
     - darker water.
   - The transition is smooth over ±6° of sun elevation.
   - Combine it with the weather overcast dimming that already exists.
   - Dev override `?time=2026-12-10T18:30Z` sets the clock.
4. **Layer hook** in `chunks.js`, exactly as in client.md:
   - `addLayer`, `onChunk` / `offChunk` with the chunk transform info,
     `update(frame)` with `sunDir` and `isNight`, `requestRender`, and
     `footprintToWorld`.
   - Layers render inside each chunk group, so they inherit the chunk
     transform. Document the coordinate conventions in a comment block.
5. **`main.js` wiring to T19:**
   - create the HUD with `createHud({root})`;
   - feed `setCity`, `setMode`, `setStats` and `setWeather` as today;
   - `onFlyTo` → the existing `flyTo`;
   - start `rt.connect()`, and `rt.watch` the view city and its
     neighbours whenever the city changes;
   - **remove** all use of the old `game/state.js` mock.
6. **Layers entry point:** create the stub `web/js/layers/index.js`
   (`export function installLayers(city, ctx) {}`), which T22 fills.
   `main.js` calls `installLayers(city, {api, rt, store, hud})` once the
   HUD exists. Also return the road centrelines in `onChunk`'s `info`, as
   in client.md: the worker already has them; transfer them as typed
   arrays.
7. **The globe mode and the LOD tiers stay unchanged**, apart from the
   data source switch.

## Acceptance

- With `make init` done (Hungary built), loading Budapest makes **zero
  requests to `/vt/` or `/tiles/`** inside Hungary: all tiles come from
  `/world/tiles/*.pmtiles` as `206` range responses. Vienna, outside the
  extract, still renders through the fallback.
- The first view loads no slower than before. Measure time-to-first-chunk
  before and after, and report both. The target is under 1 s on a warm
  cache.
- **Clicking:**
  - a building opens the server's plot card with the OSM plot ID;
  - the Parliament shows as a public building;
  - a café shows its real name.
- `?time=…T22:00Z` shows night with lit windows and street lights;
  `?time=…T12:00Z` shows full daylight; real time matches the actual sun
  in Budapest right now.
- A dummy layer registered from the console (document the snippet)
  receives `onChunk` and `offChunk` calls, and can add a mesh that moves
  correctly with pan and zoom.

## Review amendments (binding; they override anything above)

- **`store.view`:** update `store.set({view:{bbox, zoom, center}})` on
  view change (throttled to 4 Hz).
- **`footprintToWorld(ring, heightM)`** works from the snapshot ring: given a ring
  of `[lon,lat]` points and a height,
  `city.footprintToWorld(ring, heightM) → {key, footprintWorld, heightWorld}`.
  This replaces `plotMeshInfo` (client.md has been updated).
- **Acceptance** needs T11 for the server plot card. Before T11, use
  T19's mock API.

- **Admin pick mode:** with `?admin_pick=1`, don't create the HUD, don't connect `rt`, and don't call authenticated APIs. A click resolves the plot with `api.plotAt`, then posts `{type:"terra.pick", plot_id, lon, lat}` to `window.parent`, if the parent is the same origin. A message `{type:"terra.flyTo", lon, lat, zoom}` from the parent moves the camera. T25 uses this mode.
