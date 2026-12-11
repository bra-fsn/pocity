# 35 — Playable slice, end to end

**Depends on:** everything in waves 0–5, 27, 28.
**Owns:** `docs/how-to-guides/run-locally.md`, `tests/e2e/**` (new).

## Goal

One command brings the whole stack up on a laptop with a real city, and
a scripted browser run plays the first session.

## Spec

1. `make reset && make init` with a small default extract (a city-sized
   Geofabrik extract or a bbox cut) completes without manual steps:
   migrations, config publish, registry import, basemap build, weather
   bake, reality fetch, GeoIP.
2. A Playwright (or the built-in browser) script:
   - opens the gate, picks "I'm a player", sees the live map;
   - signs up through Mailpit, onboards (each of Homeless, Rent, Buy);
   - waits for two accelerated ticks (`TICK_ACCELERATION`), sees wages
     and the diary;
   - buys and lists a plot, rents it from a second account;
   - checks the snapshot tile shows the rental;
   - opens the admin dashboard with the dev password and finds the
     player and the audit rows.
3. The bot simulator (plan 23) runs 30 minutes against the stack and
   its report passes.
4. `docs/how-to-guides/run-locally.md` documents it all.

## Acceptance

The e2e script passes twice in a row from a clean `make reset`.
