# Contract: client module interfaces

The browser client is plain ES modules. Four client tasks (T19–T22, in waves 3 and 4) work
on different files. These are the interfaces between their
modules. Signatures are fixed; internals are free.

## `web/js/net/api.js` (T19)

```js
export const api = {
  // every method returns a Promise of parsed JSON, or throws ApiError {status, code, key, params}
  me(), onboarding(body), awaySummary(), returnChoice(choice),
  magicLink(email, locale), logout(),
  notifications(since), markRead(ids),
  plotAt(lon, lat), plot(plotId), cityAt(lon, lat), city(cityId), search(q, lang),
  configPublic(), professions(cityId), names(locale),
  quote(plotId), buy(plotId, maxPrice, mortgage), sellBack(plotId, confirmHomeless),
  listForSale(plotId, ask), unlist(plotId), buyListing(plotId, maxPrice),
  auctions(bbox), bid(auctionId, amount),
  rentalsSearch(params), rent(plotId, rentalId), vacate(), listRental(plotId, rentPerDay), unlistRental(rentalId),
  upgrade(plotId, kind, styleId), repair(plotId), insurance(plotId, on), deposit(amount), withdraw(amount),
  openBusiness(plotId, category, nameParts), business(id), updateBusiness(id, patch), closeBusiness(id), hire(id, accountId, wage),
  avatar(), nudge(placeId), travelQuote(toCityId), travel(toCityId, mode), training(profession), updateAvatar(patch),
  choices(), choose(slot, optionId), diary(days), places(), passport(cityId), friends(),
  council(cityId), proposals(cityId, status), propose(cityId, lever, value), vote(proposalId, yes),
  election(cityId), candidacy(cityId), ballot(cityId, candidate),
};
// It sets X-Terra-CSRF: 1 and a fresh Idempotency-Key (crypto.randomUUID()) on every mutation,
// and retries a mutation on network failure with the same key.
export class ApiError extends Error { status; code; key; params; }
```

## `web/js/net/rt.js` (T19)

```js
export const rt = {
  connect(),                     // idempotent; auto-reconnect with backoff; works anonymous
  watch(cityIds),                // replaces the watched set
  on(type, cb) → unsubscribe,    // type: "notify" | "state" | "city" | "tick" | "hazard" | "open" | "close"
};
```

## `web/js/game/store.js` (T19)

A tiny observable store for the session and player state.

```js
export const store = {
  get(),                         // { me: Me|null, spectator: bool, config: PublicConfig|null, city: {city_id,name}|null, selectedPlot: Plot|null,
                                 //   view: {bbox:[w,s,e,n], zoom, center:[lon,lat]}|null, openPanels: Set<string> }
  set(patch),
  subscribe(cb) → unsubscribe,   // cb(state, prevState)
  refreshMe(),                   // GET /me → set({me})
};
```

`store.get().spectator === true` means nobody is signed in.

## `web/js/game/hud.js` (T19): what `main.js` (T20) calls

```js
export function createHud({ root }) → hud
hud.showPlot(plot)              // plot = Plot JSON from the API (contracts/api.md)
hud.hidePlot()
hud.setCity({ city_id, name })  // also tells rt to watch this city and its neighbours
hud.setMode("globe" | "city")
hud.setStats({ chunks, loading })
hud.setWeather(sample | null)   // keep the existing weather pill behaviour
hud.toast(textOrKey, kind, params)
hud.onFlyTo(cb)                 // cb({lon, lat, zoom}): e.g. "Find me", search result, a notification's plot
hud.onSelectPlotId(cb)          // main.js registers the handler that selects and highlights a plot
hud.selectPlotId(plotId)        // panels and layers call this; it forwards to that handler
```

## `web/js/game/panels-registry.js` (T19), used by T21

```js
export function registerPanel({
  id,                 // "avatar" | "diary" | "business" | "rentals" | "civic" | "wallet" | "inbox" | ...
  icon,               // inline SVG string
  titleKey,           // i18n key
  toolbar: true,      // whether it gets a toolbar button
  requiresAuth: true,
  hotkey,             // optional, e.g. "4"
  mount(el, ctx),     // ctx = { api, rt, store, t, toast, flyTo, selectPlotId, openPanel }
  unmount(),
}) → void
export function openPanel(id, params)   // panels open each other, e.g. diary → avatar
```

T19 renders the toolbar and panel container from the registry. T21 only
calls `registerPanel` from `web/js/game/panels/index.js`, which T19
imports once.

## `web/js/city/chunks.js` (T20): the layer hook used by T22

```js
city.addLayer(layer) → remove
// layer = {
//   id,
//   onChunk(key, info, group) // a z14 chunk became visible. info = { z:14, x, y, origin:{x,y}, scale, toWorld(lon,lat,h)->Vector3, heightAt(lon,lat)->m }
//   offChunk(key)             // the chunk was evicted
//   update(frame)             // every rendered frame: { zoom, lon, lat, azimuth, time, dt, sunDir, isNight }
//   dispose()
// }
city.requestRender()            // layers call this when they change something
city.footprintToWorld(ring, heightM) // ring = [[lon,lat],…] from a snapshot tile → { key, footprintWorld: Vector3[], heightWorld } | null (null if the chunk isn't loaded)
```

The vector tiles carry **no OSM building IDs**:
- **Picking** a building resolves its plot through `api.plotAt(lon, lat)`
  (point-in-polygon on the server).
- **Overlays** for game-touched plots use the outlines and centroids in
  the snapshot tiles (storage.md).

`info.plots` is therefore not needed. Drop it from `onChunk`'s info.

## `web/js/layers/index.js` (stub from T20, filled by T22)

```js
export function installLayers(city, ctx) → void   // ctx = { api, rt, store, hud }; called once by main.js after the HUD exists
```

## Chunk road centrelines

`onChunk`'s `info` also carries
`roads: [{ cls, pts: Float32Array /* world x,y,z triplets */ }]`. These
are the road centrelines the worker already builds ribbons from, so
`me` and `crowd` can walk and drive along them.

## Snapshot data (read directly by layers)

Layers fetch `/world/snap/tiles/14/<x>/<y>.json` and
`/world/snap/city/<id>.json` with plain `fetch`. These are static public
files, not `/api`, so this is allowed outside `api.js`.
