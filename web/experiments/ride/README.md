# Ride-along camera experiment

Does a street-level, perspective "ride along" camera work on the Terrastead
map, as a first step towards driving? This folder is the prototype plus the
findings. It is opt-in and changes no game behaviour.

Status: experiment, not for production. Written 2026-12-12.

## How to try it

Dev edge (`web/` is the site root):

| What | URL |
|---|---|
| Map, ride panel in the bottom-left corner | <http://localhost:8091/?exp=ride&gate=0#@19.0640,47.5030,16> |
| Same, frozen daylight but a running clock (the crowd keeps moving) | <http://localhost:8091/?exp=ride&gate=0&time=2026-12-11T10:00Z&timescale=1.0001#@19.0640,47.5030,16> |
| Chain Bridge | <http://localhost:8091/?exp=ride&gate=0&time=2026-12-11T10:00Z&timescale=1.0001#@19.0443,47.4992,16> |
| Buda hills (Hűvösvölgyi út) | <http://localhost:8091/?exp=ride&gate=0&time=2026-12-11T10:00Z&timescale=1.0001#@19.0160,47.5130,16> |

Wait for the first chunks (a few seconds, the hash view is at zoom 16), then
press a button in the panel or a key. The panel has "go to" buttons for the
three places too.

Extra URL parameters (all optional): `zoom=16` (engine zoom the map is kept at
while riding, see "What breaks"), `fog=60,700` (fog near,far in metres),
`shadows=1` (sun shadows, off by default while riding), `borders=1` (admin
border ribbons), `sync=1` (block on the GPU each frame so the panel shows true
frame times), `dur=60` (tour length in seconds).

### Controls

| Key / button | Action |
|---|---|
| `F` / "Follow crowd car" | Pick the nearest moving crowd car and follow it (`N` = next car; it auto-switches when the car parks) |
| "Route A to B" | Click start, then destination on the map (snaps to roads); a car drives the route |
| `E` / "Drive" | Drive: `W`/`Up` gas, `S`/`Down` brake then reverse, `A`/`D` or `Left`/`Right` steer, `Space` handbrake, `Shift` boost |
| `T`, "tour: bridge/hills" | Autopilot tour with the frame-time log (see "Numbers"); result in `window.rideBench` |
| `1` / `2` / `3` or `C` | Chase cam (8 m back, 3 m up, smoothed) / hood cam (1.3 m) / orbit |
| mouse drag, wheel | Orbit around the car (switches to orbit mode) |
| `L` | Labels and badges on/off (off while riding) |
| `X` | Crowd at the game's exaggerated scale (2 to 6.5 times) instead of 1 times |
| `H` | Sun shadows on/off |
| `B` | Admin border ribbons on/off (off while riding) |
| `Esc` / "Exit" | Back to the isometric map (view, zoom and pitch restored) |

The game HUD is hidden while riding.

## How it works

- `main.js` has one 3-line hook: with `?exp=ride` it `import()`s `ride.js` and
  hands it `window.pocity`. Nothing else under `web/js/**` changed.
- `ride.js` adds a **layer** to the city (`city.addLayer`), which receives each
  z14 chunk with its road centrelines (`info.roads`), exact ground
  (`info.ground.y`) and water raster. It never touches the engine's files.
- It **wraps `renderer.render`**: while riding it draws the same scene with its
  own `PerspectiveCamera` (62 deg, 74 deg in the hood cam; near 0.25 m, far
  3.5 km), instead of the orthographic isometric camera.
- Each frame it sets `view.lon/lat` to the car, so the engine streams chunks
  around the car (the view stays at engine zoom 16 and pitch 57 deg; the
  chunk set is chosen from that hidden orthographic footprint).
- Scene coordinates: x/z are z14 tile units times `2^(dataZoom-14)`, y is
  metres times `verticalScale/9000` (the map is stretched 1.35 times
  vertically at street zoom; the camera offsets and the cars use true metres).
- `net.js` builds a road graph of the loaded chunks (global z14 tile
  coordinates), a spatial hash for snapping and its own A* router. The stock
  `planRoute` returned "straight line" for many pairs of loaded roads (it
  links samples closer than 14 m only), so it is not used.
- **Crowd cars**: the exact generator of `crowd.js` (`itineraryFor`,
  `itineraryAt`, same seeds, same clock), so the followed car is an agent the
  crowd would draw. The crowd's own car meshes are hidden and redrawn by the
  experiment at **1 times** size with a slightly better box model; crowd
  pedestrians and trains stay in the crowd layer, with their `uExag` uniform
  forced to 1.
- **Drive mode** is kinematic: bicycle steering model, speed limits per road
  class, braking and reverse, y from the road ribbon (so bridges work) or the
  exact chunk ground. The car centre may leave its lane but not the road area
  (`hw - 0.9 m` from a centreline); at the edge it scrapes, loses speed and is
  turned along the road. No building collisions: the road-area clamp already
  keeps the car off footprints, so there is no footprint check.

## Numbers

Machine: Intel Raptor Lake-S integrated GPU (Mesa, ANGLE/OpenGL), headless
Chrome 159, canvas 1280x633, device pixel ratio 1, **other agents were using
the same machine**, so treat every number as +-15%. "gpu wait" is the time a
1-pixel `readPixels` blocks after the draw calls (the CPU cost of a frame is
2 to 3 ms, so the frame is entirely GPU bound). Medians of one-second samples.
The in-app browser pane could not be used for frame rates (it is throttled to
about 2 fps while hidden), so the runs drive a separate headless Chrome through
the DevTools protocol.

Three tours of the autopilot at up to 80 km/h (22 m/s, curves slower),
daylight, 1280x633, `?sync=1`. fps = median of one-second samples (min is the
slowest second; p5 the 5th percentile second). "gpu ms" is the median time the
GPU kept the frame busy.

| Route | Duration, distance | Shadows | fps median (p5 / min) | p95 frame ms | gpu ms | draw calls | triangles | resident chunks |
|---|---|---|---|---|---|---|---|---|
| Andrassy út, Hősök tere to Oktogon | 117 s, 2.1 km | off (default) | 31.8 (26.9 / 24.8) | 37.8 | 26 | 133 to 158 | 2.4M to 2.9M | 6 to 10 |
| Andrassy út | 116 s, 2.1 km | on | 20.9 (17.4 / 16.8) | 52.9 | 45 | 133 to 158 | 2.4M to 2.9M | 6 to 10 |
| Chain Bridge, Széchenyi tér to Clark Ádám tér | 58 s, 1.0 km | off | 34.8 (30.4 / 27.7) | 31.7 | 26 | 132 to 156 | 2.5M to 3.1M | 6 to 8 |
| Chain Bridge | 57 s, 1.0 km | on | 22.2 (18.2 / 17.0) | 49.8 | 42 | 132 to 155 | 2.5M to 3.1M | 6 to 8 |
| Buda hills, Hűvösvölgyi út | 58 s, 1.1 km | off | 35.5 (26.0 / 24.9) | 31.6 | 26 | 115 to 151 | 2.1M to 3.4M | 6 to 8 |
| Buda hills | 58 s, 1.1 km | on | 21.6 (14.8 / 14.2) | 52.1 | 44 | 115 to 151 | 2.1M to 3.4M | 6 to 8 |

Together that is about 4 minutes and 4.2 km of driving: Andrássy út for 2
minutes, 1 minute on and after Chain Bridge, 1 minute up Hűvösvölgyi út in the
Buda hills (the autopilot is slower than hoped, so the routes cover the
stretches named above, not the whole of each; the raw one-second samples are in
`window.rideBench` after a tour). The worst single frame in any run was 75 to
134 ms; no run showed chunks still loading (`loading` stayed 0 in every sample).

Where the time goes (follow mode, Andrássy, 1280x720 window):

| Change (cumulative, no shadows unless stated) | gpu ms per frame |
|---|---|
| Baseline, sun shadows on | 51.8 |
| Shadows off | 30.5 |
| and building meshes hidden | 23.4 |
| buildings back, ground meshes hidden | 30.5 (ground is about free) |
| render at half resolution (640x360) | 27.7 |

The frame is vertex/triangle bound (halving the pixels saves 9%), buildings
are about a quarter of it, sun shadows about 40%. Instanced trees are about
0.8M of the 2.9M triangles.

Other numbers:

- First frame in ride mode: about 0.6 s (shader compile).
- Resident z14 chunks while riding: 6 to 10 (about 11 MB of vertex data each).
- A chunk costs about 300k to 450k triangles; the whole chunk's building mesh
  is submitted whenever any part of it is in the frustum. Trees add about
  0.8M triangles for 8 chunks (instanced, no LOD).
- `renderer.info` also logs `geometries`, `textures` (10 to 20) and `programs`;
  see `window.rideBench.samples` after a tour.

## What works

- Follow, chase, hood and orbit cams on real crowd traffic, roads, a bridge
  deck (Chain Bridge), hills and streets, in daylight with fog.
- Route mode on the loaded chunks, kinematic drive mode with a speedometer,
  road-area clamp and bridge/overpass levels (a 4.5 m level hint).
- The existing chunk meshes, ground, window shader, trees and water look
  acceptable from 3 m up and several metres away: this is a toy-city look
  (flat colours, low poly), consistent and readable.
- Crowd scale switch to 1 times works (cars redrawn, pedestrians via uniform).

## What breaks, ranked by severity

1. **GPU cost is 3 to 4 times a phone budget.** 2.4M to 3.4M triangles and
   about 150 draw calls per frame at street level, because the engine loads
   whole 1.65 km chunks (6 to 10 of them) and each chunk has one big building
   mesh, one ground mesh and one tree instance set per chunk: frustum culling
   works per mesh, i.e. per chunk, so a street canyon pays for the whole
   chunk. See the table above: about 21 fps on a desktop iGPU with the engine's
   sun shadows, 32 to 35 fps without. A mid phone was not measured and is
   unlikely to be faster. Fix: split chunk
   layers into 128 to 256 m cells (or build a street-level mesh set), tree LOD
   or cull to 150 m, no shadows or a small cascade near the camera.
2. **Streaming is driven by the isometric footprint, not the car.** The camera
   cannot ask for "chunks within 1 km ahead of me": we keep the map view at
   zoom 16 centred on the car and accept whatever footprint that gives. A car
   at 80 km/h (22 m/s) crosses a 1.65 km chunk in 75 s, so streaming kept up in
   all runs (chunk count 6 to 10, `loading` was 0 in every sample, and no pop-in
   was noticed in the screenshots, which is not a proof), but the chunk set is far larger than needed (see 1) and the shadow
   map and fog are tuned for the ortho camera.
3. **Constant-pixel border ribbons float over the street view.** Admin
   boundaries are screen-space ribbons: in perspective they become dotted
   yellow lines floating at the horizon and across bridges
   (`shots/13-border-ribbons.jpg`, `shots/14-bridge-ramp-borders.jpg`). Hidden
   by default while riding (key `B`). The same ribbon shader sizes roads in
   pixels (`prm.y / uMPP`), which would break coarse-tier roads in perspective
   too; at zoom 16 they are covered by z14 meshes, so it was not visible.
4. **Labels and badges are screen-space sprites** with `depthTest: false`
   and sizes from the ortho zoom: huge and cluttering the view
   (`shots/10-labels-clutter.jpg`). Hidden while riding (key `L`).
5. **The crowd is drawn 2 to 6.5 times larger than life**
   (`shots/12-crowd-original-scale.jpg` against `shots/11-crowd-1x.jpg`). At 1 times
   pedestrians are tiny but correct, so the crowd needs a real street-level
   model (a pedestrian is a 1.1 m capsule, a car a coloured box). The
   experiment's cars are plain boxes with a glass band and wheel stubs; the
   crowd's pedestrians have no faces or animation worth looking at from 3 m.
6. **Ground and road joins are 0.4 to 3 m off at chunk borders.** Measured
   along the east and south edges of the loaded chunks around Chain Bridge:
   mean difference 0.1 to 2.1 m, maximum 0.4 to 3.3 m, and one 22 m jump where
   a steep bank meets the carved Danube (the 4 m skirts hide cracks only from
   above). A secondary road crossing one border has a 2.5 m ground step beside
   it. At driving speed these read as bumps and sliver triangles
   (`shots/14-bridge-ramp-borders.jpg`, `shots/18-junction-pitch.jpg`). Roads
   are cut at every mesh line, but ground and road disagree on ramps and
   junctions, where the car pitches abruptly (the experiment clamps the pitch
   to +-17 deg and smooths it).
7. **Building facades up close** are a flat colour with procedural windows
   that smear at grazing angles and fade to a blur beyond a few metres
   (`shots/16-facade-closeup.jpg`); no doors, no ground floor, giant awnings,
   no thickness. Acceptable for a few seconds from a chase cam, not for a
   hood cam crawling along a wall. Buildings are also 1.4 (render) times 1.35
   (street exaggeration) taller than real, which makes the canyon feel narrow.
8. **Vertical stretch of 1.35 times** applies to terrain and buildings but
   not to the camera or cars, so hills are 35% steeper than a car's true
   attitude. The experiment pitches the car by the visual slope.
9. **Road levels.** On bridge ramps and the embankment the nearest road can
   be another level (bridge deck above street); the 4.5 m level hint avoids
   it but there are 2 to 4 m height jumps when a route changes level. Tunnels
   are not in `info.roads` at all (the Buda Castle tunnel is a dead end).
10. **Draw distance and fog.** Fog is set to 60 to 700 m in scene units; beyond
    the z14 chunks the z12 tier shows as pale decimated hills, fine for
    haze. No hard chunk edge was seen at 80 km/h, but the loaded radius is
    only an accident of point 2. Near plane 0.25 m, far 3.5 km: no
    near-plane clipping at the kerb or in hood cam and no z-fighting between
    ground, roads and markings was seen (24-bit depth).
11. **Daylight only.** Night adds car lights and lit windows in the engine, but
    the experiment's cars have no headlights and `uNight` is not forwarded.
    Not evaluated.

## What integration would take

Rough, for one developer who knows the engine:

- **Ride camera for trips (plan 37 section 4): M (about 2 weeks).**
  Make `main.js` accept a camera provider (`renderer.render(scene, activeCamera)`
  and `frameState()` without an orthographic assumption), port `net.js` as a
  `layers/ride.js` using the trip layer's real paths instead of crowd
  itineraries, and a proper vehicle/ped asset set at 1 times. Hide labels,
  badges, borders and plot overlays per mode (a `visibleIn` flag on the
  layers).
- **Performance (the real cost): M/L.** Cell-split chunk meshes (so culling and
  triangle count follow the camera), tree LOD, near-only shadows, a chunk
  request API by radius and direction ("everything within 600 m, nearest
  first") instead of the isometric footprint, and a mobile budget of at most
  500k triangles and 60 draw calls. Without this the feature runs at 20 to 35
  fps on a desktop iGPU.
- **Driving mode on top: S/M (about 1 week)** once the above exists. The
  kinematic car, road-area clamp and bridge levels in `net.js` are about 300
  lines and work; remaining work is tunnels and parking lots (not in the road
  data), collision with traffic by distance, mobile touch controls and sound.
  Free roam (off the road network) is a different feature (L).

## Verdict

- **Ride-along camera: yes, but only after the performance work.** It already
  looks like a charming low-poly toy on Andrássy út and on Chain Bridge, and
  the follow/route mechanics are cheap. At today's triangle budget it is a
  desktop-only demo.
- **Driving: not now.** It works mechanically and was fun in the prototype,
  but the data gaps (tunnels, 0.4 to 3 m ground seams, 1.35 times stretch,
  box facades) show at the speed and distance the player controls, and it
  needs the same performance work first. Do it only if the ride-along passes
  the success criteria in the research note (p95 frame time on a mid phone, no
  visible ground gaps along common commute routes).

## Screenshots (`shots/`, 1100 or 960 px wide, daylight unless noted)

`00-overview-panel` the map with the ride panel; `01-chase`, `02-hood`,
`03-orbit` camera modes on a crowd car; `04-drive-hood` driving on Andrássy
út; `10-labels-clutter`; `11-crowd-1x` and `12-crowd-original-scale` (same
moment, the orange capsule is a pedestrian at 6.5 times); `13-border-ribbons`
and `14-bridge-ramp-borders` (border ribbons, shown on purpose);
`15-chain-bridge`; `16-facade-closeup`; `17-buda-hills`;
`18-junction-pitch` (ground and road at a junction, car pitched by a level
change).

## Files

- `ride.js`: camera modes, render wrapper, UI panel, measurements, tours.
- `net.js`: road network, snapping, router, crowd-itinerary access, kinematic car.
- `shots/`: screenshots (small JPGs, about 0.6 MB in total).
- The opt-in hook is in `web/js/main.js` (search for `exp=ride`).
