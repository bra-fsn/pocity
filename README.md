# Pocket City — Isometric Earth

A raised-relief world map. The camera is a true isometric (orthographic, equal-axis) view: drag to travel, scroll to zoom, and keep going east or west — the world wraps. Oceans, trenches, and land use real elevation; rivers, lakes, and named seas are drawn on top.

This proof of concept is Three.js in the browser, because a GPU terrain client is the shortest path to a map you can actually fly. The page is static files behind nginx. A later version can move the tile and mesh pipeline into Rust without changing the map.

## Run

Docker only — nothing is installed on the host.

```bash
make up
```

That copies `.env.example` to `.env` if you don't have one, starts Postgres, NATS, object storage, Mailpit and the edge, then runs the quick init jobs (`migrate`, `config-publish`) and the app and data profiles.

On the first run, also build the world (the Hungary OSM extract, the plot registry, and the map tiles). This downloads a country extract and can take a long time:

```bash
make init
```

`make init` is `make up` followed by `make world`. Later extract refreshes are `make world` on its own.

- Game: http://localhost:8091
- Mailpit: http://localhost:8025
- Admin: http://localhost:8091/admin/ with the dev login `dev` / `terrastead-dev-admin` (**dev only**: the hash is in `.env.example`; set your own with `terra-admin hash-password` for anything shared)
- Grafana: http://localhost:8091/admin/grafana/ after `make obs` (same login as `/admin/`; Grafana has no separate password)

The edge listens on `127.0.0.1` only. `.env.example` sets `TERRA_DEV=1` to allow the shipped dev JWT secret; remove it and replace `JWT_SECRET` outside your laptop. In `.env`, write `ADMIN_USERS` in single quotes (the hash contains `$`; unquoted, compose and the shell treat it as variables).

`web/` is bind-mounted, so client edits show on reload. Nginx config changes need `make up` again so the edge image rebuilds. `PORT=8090 make up` serves the game on another host port. Stop the stack with `make down`. Volumes are kept.

To switch the map extract, edit `.env`:

```
OSM_EXTRACT_URL=https://download.geofabrik.de/europe/hungary-latest.osm.pbf
OSM_EXTRACT_NAME=hungary
```

Then run `make world`. Search uses the local Photon index at `GEOCODER_URL` (default `http://photon:2322`); start it with the optional search profile, `docker compose --profile search up -d`. `PHOTON_REGION` picks its extract (`hungary` locally, `planet` in production).

Guides: [run locally](docs/how-to-guides/run-locally.md), [admin password hash](docs/how-to-guides/create-admin-password-hash.md), [scratch test database](docs/how-to-guides/recreate-test-database.md). All docs: [docs/README.md](docs/README.md).

## Controls

- Drag, or the arrow keys, to pan. Scrolling past 180° brings you back in from the other side.
- Scroll, the slider, or `+` / `-` to zoom. Double-click zooms in on a point.
- The compass, or `R`, turns the view by a quarter.
- The place list flies to oceans, rivers, ranges, and one canyon.

The readout under the title is the real elevation at the center of the view. “Relief ×N” is how many times the vertical scale is stretched compared with the ground, so mountains and trenches stay visible from orbit and settle toward true scale as you zoom in.

## Translations

UI text lives in `web/locales/<locale>.json` (en, hu, de, es, fr, pt, ja); the terms are in `web/locales/GLOSSARY.md`. After touching any string, run the extraction check ([guide](docs/how-to-guides/check-translations.md)). It needs only Node, not Docker, and exits non-zero on hardcoded DOM text, keys used in code but missing from `en.json`, and keys missing in another locale:

```bash
node tools/i18n-check.mjs
```

Reviewed exceptions go in `web/locales/allowlist.txt`. The language picker is in the settings popover and the sign-in dialog.

## Data

- Terrain and bathymetry: [AWS Terrain Tiles](https://registry.opendata.aws/terrain-tiles/) (Terrarium RGB), from GMTED2010, ETOPO1, and SRTM.
- Rivers, lakes, and marine names: [Natural Earth](https://www.naturalearthdata.com/) 1:50m, public domain.
