# 37 — Living city: traffic, planes and visible avatar trips

**Depends on:** 22 (crowd and `me` layers), 36 (public transport routes
and vehicles), 18 (city snapshots), 20 (world source, day and night),
13 and 16 (avatar activity, routine and travel).
**Owns:**
- `web/js/layers/crowd.js` and `web/js/layers/air.js` (new);
- `web/js/layers/trip.js` (new);
- the `trip` field of the avatar activity in
  [contracts/api.md](../../../reference/contracts/api.md);
- `config/traffic.yaml` (new);
- the `/world/air/` keys in
  [contracts/storage.md](../../../reference/contracts/storage.md).

## Goal

A city on screen feels inhabited at every hour, and your own avatar is
visibly part of it. People walk, cycle and drive on the real streets.
Buses and trams run their routes (plan 36). Planes take off and land at
real airports. When you send your avatar somewhere, you can follow it out
of its front door, to the stop, onto the tram and in through the door at
the other end. It costs the server nothing beyond what plan 36 already
publishes.

## Principles

- **Client-side and deterministic.** Background life is generated in the
  browser from public aggregates (snapshot metrics, POIs, road classes,
  the hour, the weather) plus seeds. Two viewers see broadly the same
  street. Only the player's own avatar trip comes from the server.
- **Readable over realistic scale.** People and vehicles are drawn larger
  than life, as in city builders (see plan 22's follow-up fix), and their
  density reflects reality only in relative terms.
- **Budgeted.** Hard caps per kind, spawning only near the camera, the
  frame scheduler in `layers/index.js` (per-kind fps, idle pause, frozen
  clock, reduced motion), and LOD that switches entire kinds off with zoom.

## Spec

### 1. Street life that depends on the place

Today the crowd budget is one number per view (snapshot metrics × hour ×
weather). Make it local:

- **Footfall per road segment.** Weight the pedestrians on each segment by
  nearby POIs (shops, cafés, stations, schools, offices) within about 150 m,
  by road class (pedestrian streets and squares highest, motorways zero),
  and by the hour curve of the dominant POI class, reusing the occupancy
  curves from `web/js/city/occupancy.js`. Examples: shopping streets fill at
  midday and on Saturdays, office districts at 8–9 h and 17–18 h, nightlife
  streets late on Fridays, schools at the start and end of the school day.
- **Traffic per road segment.** Weight vehicles by road class (primary and
  trunk busiest; residential quiet), the hour (rush-hour peaks, a night
  floor), and the day type (weekend mornings quiet).
- **Vehicle mix**, from `config/traffic.yaml`, optionally by country (more
  scooters in southern Europe and Asia, more bikes in the Netherlands and
  Denmark): car, van, bike, motorbike and delivery scooter, and a few taxis
  near stations and hotels. Bikes use cycleways where the basemap has them.
- **Behaviour, kept cheap:** vehicles slow at junctions and stop briefly at
  junctions on primary roads (a fake signal cycle seeded per junction).
  Pedestrians cluster at shop doors and stops. Rain thins pedestrians and
  brings out umbrellas; snow slows everything.
- **Night:** headlights and tail lights, lit bus interiors, and fewer but
  visible people near nightlife POIs.

### 2. Public transport on the street (with plan 36)

Plan 36 draws buses, trams and trains on their routes. This plan adds:

- passengers who visibly wait at busy stops at rush hour, and board or get
  off when a vehicle stops (a short fade between the stop and the vehicle);
- where no GTFS feed exists, generic buses on major roads (seeded, no
  timetable), so every city has some public transport, marked as not real
  in the inspect card.

### 3. Planes

- **Airports:** from the basemap's `aerodrome` POIs and runways
  (`aeroway=runway` lines, added to the mapbuild output if missing).
- **Schedule mode (everywhere, free):** an airport's daily movements are
  estimated from its size class (international, regional, small) with a
  diurnal curve and a night curfew where typical. Planes take off and land
  along the runway heading, climb or descend on a straight path, and fade
  out at about 30 km. They are visible from zoom 9 at altitude and close up
  on approach.
- **Live mode (optional, later):** ADS-B positions are available from
  community networks (OpenSky Network, adsb.lol, ADS-B Exchange). Their
  licences differ: OpenSky is free for non-commercial research only. Check
  the licence before use, prefer a feed that allows commercial use, and
  never use a paid aggregator API (local-first). Until a licence is clear,
  only schedule mode ships.
- **Inter-city avatar flights** (game design "Location and travel") draw the
  avatar's plane along the great-circle route at the ×24 travel speed, from
  the zoomed-out globe.

### 4. Visible avatar trips

When the avatar moves (a nudge, the daily routine, commuting, travel), the
server records a **trip** with legs. The client plays them back.

- **Contract:** `activity.trip = {legs: [{mode, from, to, depart, arrive,
  route_ref?}]}` with `mode` one of walk, wait, bus, tram, metro, train,
  bike, car, plane. Positions are lon/lat, times are game time, and
  `route_ref` is a plan 36 trip id when a real line is used. The API owns
  the plan; the client never decides where the avatar is.
- **Planning (server, `terra-core::economy::travel`):** the walk
  distance and walking speed from the street graph (or straight-line × 1.3
  until a graph exists); a transit leg when plan 36 has a line connecting
  stops near the origin and destination, and walking would take longer than
  a configurable threshold; a bike or car leg if the avatar owns one (game
  design: vehicles as a purchase). The coin cost of the fare follows the
  existing travel costs.
- **Client playback (`layers/trip.js`):**
  - the avatar leaves through the building's entrance (the footprint
    edge nearest the street);
  - it walks the sidewalk to the stop, waits (visibly, with the stop
    highlighted), and becomes a passenger in the matching plan 36 vehicle,
    which the camera can follow;
  - it gets off and walks to the destination's entrance.
  The "follow avatar" camera mode tracks every leg. The diary records the
  trip ("took tram 4; it was 3 minutes late", plan 36 §5).
- **Fallback:** without a transit line, the walk (or bike or car) leg goes
  straight to the destination.

### 5. Budget and LOD

| Kind | Visible from | Cap near the camera |
|---|---|---|
| Pedestrians | z15.5 | 400 |
| Cars, vans, bikes, motorbikes | z15 | 250 |
| Buses and trams (plan 36) | z14 | 2,000 per city |
| Planes | z9 | 60 |
| Own avatar and its vehicle | always | 1 |

Under 2 ms per frame for everything on a mid-range laptop. When nothing
is moving because the clock is frozen, the scheduler draws nothing, and
decorative motion pauses after the idle timeout (see the plan 22 throttling
in `layers/index.js`).

## Tests

- **Unit (node):**
  - footfall and traffic weights per segment for a fixture of POIs and
    road classes at given hours (a shopping street at noon above a
    residential street at noon, an office district at 8 h above 22 h);
  - the vehicle mix by country;
  - airport movement counts by size class with the curfew;
  - the take-off and landing path geometry;
  - trip playback interpolation per leg (position at time t, the handover
    from wait to vehicle).
- **Unit (Rust):** trip planning (walk only, walk–tram–walk, a vehicle
  owner), fare costs, deterministic output for the same inputs.
- **Integration:** a nudge to a place 3 km away along a plan 36 tram line
  returns a three-leg trip, and the client follows it end to end in the
  built-in browser.

## Acceptance

- Budapest at 8:30 on a weekday: busy pedestrians around offices and
  stations, a car-heavy Nagykörút, quiet residential side streets; at
  23:00 on a Friday: people around nightlife POIs, few elsewhere, cars with
  headlights.
- Ferenc Liszt Airport (BUD) shows take-offs and landings on its runway
  headings during the day and few at night.
- Sending the avatar to a café 3 km away along tram line 4/6 shows it
  leaving the building, walking to the stop, riding the tram and walking
  in; the diary mentions the tram.
- The frame budget and the idle rules hold.
