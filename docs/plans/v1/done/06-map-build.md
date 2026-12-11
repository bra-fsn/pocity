# 06 — Basemap and terrain PMTiles (local-first tiles)

**Wave:** 1.
**Depends on:** T01 (Floci, the `terra-world` bucket, the `mapbuild`
compose service).
**Owns:** `services/mapbuild/**`.

## Goal

Replace the two third-party tile proxies (OpenFreeMap vector tiles and
AWS Terrarium elevation) with **our own static PMTiles archives** in
object storage. The client can then read them with HTTP range requests
through the edge, with no tile server and no rate limits.

## Read first

- [contracts/storage.md](../../../reference/contracts/storage.md): the keys and the
  manifest;
- [docs/explanation/weather.md](../../../explanation/weather.md): the "Local-first data policy" table;
- [docs/explanation/city-engine.md](../../../explanation/city-engine.md): what the client reads today:
  `/vt/{z}/{x}/{y}.pbf` in the OpenMapTiles schema, and `/tiles/{z}/{x}/{y}.png`
  Terrarium tiles.

## Spec

**Container:** `services/mapbuild/Dockerfile`, based on
`eclipse-temurin:21-jre`, with:
- the **Planetiler** jar, version pinned and downloaded at build time,
  checksum verified;
- the **`pmtiles`** CLI (go-pmtiles release binary, pinned);
- `python3` with `pillow`, `numpy`, `boto3` and `mercantile`.

**Entrypoint:** `build.sh`, which:
1. **Basemap:**
   - Run Planetiler with the default OpenMapTiles profile on
     `OSM_EXTRACT_URL`, sharing the downloaded file with T05 through the
     same named volume `osmcache` (ask T01 if it's missing). Use the
     flags `--download` (Natural Earth, water polygons, lake centrelines),
     `--languages=en,hu,de,es,fr,pt,ja` and `--output=/out/basemap.pmtiles`.
   - Keep `name:xx` for those languages, so the client can show
     localised labels.
   - The output must keep the **same layer and field names** the client
     uses now (`building` with `render_height`, `transportation`, `water`,
     `landuse`, `landcover`, `park`, `place`, `poi`, `boundary`,
     `housenumber`, `transportation_name`, `water_name`, `waterway`).
   - Allow `PLANETILER_ARGS` from env for extras, such as memory.
2. **Terrain is not packed here.** Elevation is global from day one. It
   is served through a **read-through cache** of the AWS Open Data
   Terrarium tiles at `/world/terrain/{z}/{x}/{y}.png`, z0–14 for the
   whole planet: the edge in T01 locally, the CDN in production. A
   pre-packed planet pyramid at z14 would be several TB, mostly never
   viewed; the cache stores only what players actually look at. Nothing to
   build in this task.
3. **Upload** `basemap.pmtiles` to `s3://terra-world/tiles/` with multipart
   upload (boto3, path-style, endpoint from env). Set `Content-Type:
   application/vnd.pmtiles` and `Cache-Control` as in storage.md.
4. Write `tiles/manifest.json` **last**.
5. **Idempotent:** if the extract's checksum and the jar version match
   the previous manifest, skip the basemap.

## Acceptance

- `docker compose --profile init run --rm mapbuild` uploads
  `basemap.pmtiles` and `manifest.json`.
- `curl -r 0-16383 localhost:8091/world/tiles/basemap.pmtiles` returns
  `206` with the PMTiles magic bytes `PMTiles`.
- `pmtiles show` on the basemap prints sensible metadata: the bounds
  cover Hungary, and the zoom ranges are as specified.
- `pmtiles tile basemap.pmtiles 14 9059 5729` (downtown Budapest)
  decodes, with `building`, `poi` and `transportation` layers.
- `services/mapbuild/README.md` explains:
  - how to build for another extract;
  - expected times and sizes;
  - the licences: OSM ODbL attribution, and Terrarium sources
    (SRTM/GMTED/ETOPO).

## Out of scope

The client switch to PMTiles (T20). Global z10+ terrain (later, in
production).

## Planet build (production path)

The same container must build the **whole planet**:
`OSM_EXTRACT_URL=https://planet.openstreetmap.org/pbf/planet-latest.osm.pbf`,
plus suitable `PLANETILER_ARGS`.
- **Machine and size:** Planetiler documents a planet build at a few
  hours on a 16-core, 64–128 GB RAM machine, with an output of roughly
  80–120 GB of PMTiles.
- **Docs:** record the recommended machine size and flags in the README.
- **Multipart upload** must handle a file of that size.
- **Acceptance:** you don't need to run the planet build. Do run a
  second, small extract (e.g. Monaco) to prove the pipeline has no
  Hungary-specific assumptions.
