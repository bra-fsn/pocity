# 22 — Client map layers: rentals, ownership, broken buildings, auctions, walkers

**Wave:** 4.
**Depends on:** T20 (the layer hook), T18 (snapshot tiles) and T19
(store and api).
**Owns:** `web/js/layers/**`. Fill T20's stub `installLayers(city, ctx)`
in `web/js/layers/index.js`.

## Goal

Make the shared world **visible on the map**:
- who owns what;
- where you can rent, and for how much;
- which buildings are broken bargains;
- where auctions run;
- your own avatar walking its real streets, and a believable crowd of
  simulated people and cars that makes cities feel alive, at zero
  server cost.

## Read first

- [contracts/client.md](../../../reference/contracts/client.md): the layer hook, and the
  snapshot files;
- [contracts/storage.md](../../../reference/contracts/storage.md): the snapshot tile shape;
- the "Visible life is generated on the client", "Renter" (the rental
  map), "Taxes, bankruptcy and abandoned property" (broken buildings) and
  "Avatars" sections of [docs/explanation/game-design.md](../../../explanation/game-design.md).

## Layers

All layers implement the layer interface and call `city.requestRender()`
when they change.

| Layer | Behaviour |
|---|---|
| `ownership` | For each visible chunk, fetch `/world/snap/tiles/14/x/y.json`: 404 means empty; refetch at most every 60 s, or on an `rt` `city` event touching that tile. From each plot's outline `g` and height `h`, draw a slightly inflated **coloured rim at the roof edge plus a soft ground ring**: **mine** green, **other players** blue (with the owner's display name as a small label on hover/select), **landmark** gold, **bankrupt** handled by the `broken` layer. Your own plots come from `store.me.holdings`, so they show without waiting for the snapshot |
| `broken` | For `s:"bankrupt"` plots: **a boarded-up look.** Darken and desaturate a box over the footprint up to `h`, draw plank decals (a small canvas texture), weeds as tiny instanced green tufts around the base, and a bouncing **"For sale — cheap!"** sign billboard with the fire-sale price. Clicking it selects the plot (the plot card shows Bid) |
| `rentals` | **Zoomed out** (zoom below 15.5): call `api.rentalsSearch({bbox})` on view change (debounced 400 ms) and draw **cluster bubbles** (circle + count + "from 45"), sized by count. **Zoomed in:** draw **price pins** above vacant buildings, as small rounded tags. They are visible only while the rentals panel is open or a "Rentals" map toggle is on (add a small toggle chip to the map, from this module, positioned bottom-left above the attribution). Tapping a pin selects the plot |
| `auctions` | A gavel icon pin with a countdown ring over open auctions (`api.auctions(bbox)`), refreshed every 60 s. It pulses when you are outbid |
| `me` | **Your avatar on the map:** a small chibi figure billboard (the same procedural face as T21's avatar panel, imported from `web/js/game/panels/face.js`), standing at `avatar.lon/lat`. It **walks** along the road network between the activity places: build a tiny path along `info.roads`, the road centrelines; walk in a straight line only when no road is within 50 m. It reacts to `rt` `state` updates. A "zzz" bubble at night when asleep. A speech bubble with a mood emoji drawn as SVG |
| `crowd` | **Procedural pedestrians and cars**, client-side only. Use deterministic seeds per chunk. The density comes from the city snapshot metrics (`avatars_present`, `business_count`), the local hour (rush hours, quiet nights) and the weather (fewer people and umbrellas in the rain). Pedestrians are instanced low-poly capsules walking along sidewalks; cars are instanced boxes driving along road ribbons, lane-offset. Spawn only in the chunks nearest the camera, within a budget (≤ 400 pedestrians, ≤ 150 cars), and fade by zoom (zoom ≥ 15.5 only). Animate in the vertex shader where possible. Render at most 30 fps when only the crowd is moving, so render-on-demand still saves power |

## Constraints

- **Performance:** no per-frame allocation in the update loops. The
  instanced meshes are allocated once per chunk. The whole layer set
  adds at most 3 ms per frame on a laptop iGPU at zoom 16 in Budapest:
  measure it with `performance.now()` around `update`, and report it.
- **Determinism:** two viewers see broadly the same crowd for the same
  place and time: seed by `(chunk key, minute of day)`.
- **Safety:** labels show only name-builder display names.

## Acceptance

- After T12 and T18 land, buy a plot in account A: account B sees the
  blue rim within about 60 s of the next tick, and account A sees green
  immediately.
- A test plot forced bankrupt shows the boarded-up look, the sign with
  its price, and the weeds.
- At zoom 14 the rental bubbles show counts; at zoom 17 there are price
  pins. Tapping a pin opens the plot card with **Rent here**.
- Your avatar figure walks between home, work and the lunch place over
  an accelerated day.
- Downtown Budapest at 08:30 local time is visibly busier than at 03:00.
  In the rain there are fewer pedestrians, with umbrellas.
- The frame-time budget is met. Include the numbers in the report.

## Review amendments (binding; they override anything above)

- **Depends** also on T21 for `face.js` (same wave). Until it lands,
  stub a local `layers/face-fallback.js` with a simple coloured figure,
  and switch to T21's `face.js` once it exists.
- **Rentals layer visibility:**
  `store.get().openPanels.has("rentals")` or the map toggle.
- **Selecting a plot** goes through `ctx.hud.selectPlotId(id)`.
- **The `me` layer** uses the `lon`/`lat` in `avatar.activity`, and the
  places from `api.places()`.
- **Overlays on footprints** use `city.footprintToWorld(ring, h)` (see
  T20's amendments).
