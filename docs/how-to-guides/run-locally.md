# Run the local stack

Docker only: nothing is installed on the host. The full reference text,
including the extract settings and ports, is in the repository
[README.md](../../README.md#run); this page is the short path.

1. Start the platform (creates `.env` from `.env.example` if missing,
   starts Postgres, NATS, object storage, Mailpit and the edge, runs the
   `migrate` and `config-publish` jobs, then the app and data profiles):

   ```bash
   make up
   ```

2. On the first run, build the world (the OSM extract, the plot registry
   and the map tiles). This downloads a country extract and can take a
   long time. `make init` is `make up` followed by `make world`:

   ```bash
   make init     # first run
   make world    # later extract refreshes
   ```

3. Open the game at http://localhost:8091, Mailpit at http://localhost:8025,
   and the admin dashboard at http://localhost:8091/admin/ (dev login only;
   see [create-admin-password-hash.md](create-admin-password-hash.md)).
   Grafana is at `/admin/grafana/` after `make obs`.

Other targets: `make down` (keeps volumes), `make reset` (deletes volumes
after confirmation), `make logs s=<service>`, `make psql`, `make test`,
`make test-db`, `make sim`. `PORT=8090 make up` serves the game on another
host port. To change the map extract, edit `OSM_EXTRACT_URL` and
`OSM_EXTRACT_NAME` in `.env` and run `make world`.

## A second, throwaway stack with a small city (e2e)

To try the whole game without touching your dev stack, use a separate
compose project and env file. `.env.e2e` is git-ignored; start from
`.env.example` and change these values:

```bash
cp .env.example .env.e2e
# edit .env.e2e:
#   COMPOSE_PROJECT_NAME=terrastead-e2e
#   OSM_EXTRACT_URL=https://download.bbbike.org/osm/bbbike/Budapest/Budapest.osm.pbf
#   OSM_EXTRACT_NAME=budapest-bbbike      # a city extract, 60 MB, matches featured_city
#   TICK_ACCELERATION=600                 # one game hour per 6 s
#   TICK_EPOCH=<today>T00:00:00Z          # else game time runs years ahead
DC="docker compose -p terrastead-e2e --env-file .env.e2e"
$DC up -d --build
$DC --profile init up -d --build migrate config-publish && $DC wait migrate config-publish
$DC --profile init run --rm geoip
$DC --profile world up -d --build registry-import mapbuild   # about 15 minutes
$DC --profile app --profile data --profile obs up -d --build
```

The host ports (8091, 5432, 4222, 4566, 8025, 1025) are fixed, so stop the
dev stack first with `docker compose -p terrastead stop` (this keeps its
volumes; start it again with `docker compose -p terrastead start`). Stop the
e2e stack with `$DC --profile app --profile data --profile obs --profile world
--profile init stop`; delete it with `down -v` **on the e2e project only**.

Things that are not obvious:

- After pulling new code, run `migrate` again (`make up` does). An api
  image that is newer than the schema fails with "column ... does not exist".
- Under `TICK_ACCELERATION` the whole game clock runs fast: a player's coins
  run out within minutes of real time. Sign in and play soon after onboarding,
  or lower the acceleration.
- The admin is behind basic auth (user `dev`, password `terrastead-dev-admin`
  from `.env.example`). In the browser pane open
  `http://dev:terrastead-dev-admin@localhost:8091/admin/` once, then
  `/admin/`.
- Magic links are limited to 3 per hour per address. For repeated test
  sign-ins use new addresses, or `delete from game.login_tokens where email = ...`.
- The mail is in Mailpit (`http://localhost:8025`). `curl
  localhost:8025/api/v1/search?query=to:<address>` lists it.
- The first map load takes 15 to 20 seconds in a software-rendered browser
  (building the relief), with no server request pending.
- Buying a home at onboarding needs about 1 300 coins even for the cheapest
  plot (30% down on a 4 400 coin shed); the starter grant is 1 200, so the
  "Buy" option cannot be completed from the grant alone.
- Bot simulator against this project: `$DC --profile sim run --rm --build
  --user "$(id -u):$(id -g)" sim --scenario e2e-50` (50 bots, 4 game days,
  about 10 minutes at acceleration 600). The scenario's `tick_acceleration`
  must equal the stack's.

The end-to-end plan is [35](../plans/v1/wip/35-playable-slice-e2e.md).

## S3 data lost / buckets missing

Symptoms: `/world/tiles/manifest.json` and the basemap return 404, the
`snapshot` log shows `flush failed` (with the cause after the colons), and
`loki` or `mimir` restart in a loop with an S3 404.

Floci keeps everything in memory unless told otherwise, so recreating its
container emptied it. `compose.yaml` now sets `FLOCI_STORAGE_MODE=persistent`
(every write goes to the `s3data` volume at `/app/data`). A Floci container
that started before that setting existed is still empty after the next
recreate, so restore it once:

```bash
DC="docker compose --env-file .env"        # e2e: docker compose -p terrastead-e2e --env-file .env.e2e
$DC up -d floci s3-init                    # recreates the buckets (idempotent)
curl -s localhost:4566/ | grep -o '<Name>[^<]*'   # terra-world terra-private terra-obs
$DC --profile init up -d config-publish    # config bundle
$DC --profile world run --rm mapbuild      # re-uploads the PMTiles from the cache, no rebuild
$DC --profile app --profile data --profile obs restart weather reality snapshot loki mimir
```

`mapbuild` only rebuilds when the extract or Planetiler version changed; with
the archive still in the `osmcache` volume it uploads and exits. The weather
service bakes the current cycle again after the restart, and the snapshot
service rewrites `snap/` within a few seconds. The GeoIP database lives in a
volume, not in S3.

Self-healing: `s3-init` depends on Floci with `restart: true`, and every
service that writes to S3 depends on `s3-init` with `restart: true`. A plain
`docker compose up -d` that recreates Floci therefore re-runs `s3-init` and
restarts those services. Restarting Floci by name (`up floci`, `restart floci`)
does not propagate; run `up -d` for the whole stack instead. `s3-init` logs a
warning that the public bucket policy was not applied: Floci answers
`AccessDenied` to `PutBucketPolicy`, and the bucket is readable without it.

## Debug URL parameters for the clock

The sun, the window lights, the weather frames and the HUD local time all read
one client clock (`web/js/clock.js`). It is the real time, because the world is
the real Earth; `TICK_ACCELERATION` only speeds up the economy.

- `?time=2026-12-10T18:30Z` freezes the clock at that UTC instant.
- `?timescale=600` runs the clock 600 times faster from page load (a day in
  about 2.5 minutes), so you can watch the terminator, the window lights and
  the HUD time move. Combined with `?time=` it starts from that instant.
  Values from above 0 up to 1000000 are accepted.

A position goes in the hash as `#@lon,lat,zoom` (longitude first). Any deep
link skips the landing gate. Zoom runs from 1.7 (whole globe) to 17.6.

### Try it yourself

Open these in any browser against your local stack (`http://localhost:8091`,
or whatever port your edge uses). Leave each page untouched.

| What to watch | URL |
|---|---|
| The day/night line sweeping west over the globe (a full day in about 2.5 min) | `/?time=2026-12-10T06:00Z&timescale=600#@0,20,2` |
| Dusk falling on Europe, then night | `/?time=2026-12-10T14:00Z&timescale=600#@15,48,4` |
| Window lights in Budapest: busy at 20:00, sparse at midnight, near dark by 03:00 (local time is UTC+1 in December) | `/?time=2026-12-10T18:00Z&timescale=120#@19.05,47.5,15.5` |
| The same night in downtown Los Angeles (UTC−8) | `/?time=2026-12-11T03:00Z&timescale=120#@-118.24,34.05,15.5` |
| One frozen instant, for comparing screenshots | `/?time=2026-12-11T08:00Z#@-118.24,34.05,15.5` |
| The weather chip's moon icon (clear night in a city) | `/?time=2026-12-11T08:00Z#@-118.24,34.05,14` |
| Friday-night lights (Friday 11 December) | `/?time=2026-12-11T20:00Z&timescale=120#@19.05,47.5,15.5` |

What to check:

- The HUD local-time pill runs at the chosen speed. Where the city's time zone
  is not known, its tooltip says "(estimated)".
- At 600× the line moves about 2.5° of longitude per second. At 120× the
  window lights change about every half second (one game minute), and windows
  go dark one by one, not all at once.
- Zooming in or out while the clock runs must not snap the lighting. The
  globe shading and the city lights hand over between zoom 12.6 and 14.
- To check real time without speed-up, open a page without `?timescale`. The
  line moves about 0.25° a minute, so compare two screenshots taken
  10 minutes apart.
- In the browser console, `window.pocity.stats()` shows `renders`. On an idle
  page in real time it should grow only every 20–30 s.

Weather frames follow `?timescale` but not a frozen `?time=`. Clouds still
show the latest real forecast frames, so at high speed they jump between
frames.

An idle page repaints only when a time-derived value changed: about every
25 s at globe zoom, every 20-30 s at city zoom for the sun, once a minute for
the window lights. Check it with `window.pocity.stats()` (`renders`).
