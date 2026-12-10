# T06 — Basemap and terrain PMTiles (local-first tiles)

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

- [contracts/storage.md](contracts/storage.md): the keys and the
  manifest;
- [docs/weather.md](../weather.md): the "Local-first data policy" table;
- [docs/city-engine.md](../city-engine.md): what the client reads today:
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
2. **Terrain:**
   - Build a Terrarium PNG pyramid:
     - z0–7 for the whole world (about 22k tiles);
     - z8–14 only inside the extract bbox, extended by 20 km;
     - z15 only inside `TERRAIN_DETAIL_BBOX` (Budapest metro, which is
       small).
   - Source: download the tiles from the AWS Open Data bucket
     `elevation-tiles-prod/terrarium` (no key, no rate limit). Cache them
     in the shared volume at `/tilecache/terrarium/{z}/{x}/{y}.png` (T05
     fills part of it), and skip tiles already present.
   - Pack the pyramid into `/out/terrain.pmtiles` with `pmtiles convert`
     from a directory or MBTiles. Set the tile type to png and record
     `minzoom`, `maxzoom` and `bounds` in the metadata.
   - Print the counts and size. Hungary at z8–14 plus the world at
     z0–7 should be roughly 60–90k tiles and under 3 GB.
3. **Upload** both files to `s3://terra-world/tiles/` with multipart
   upload (boto3, path-style, endpoint from env). Set `Content-Type:
   application/vnd.pmtiles` and `Cache-Control` as in storage.md.
4. Write `tiles/manifest.json` **last**.
5. **Idempotent:** if the extract's checksum and the jar version match
   the previous manifest, skip the basemap. Terrain is skipped per tile.

## Acceptance

- `docker compose --profile init run --rm mapbuild` uploads
  `basemap.pmtiles`, `terrain.pmtiles` and `manifest.json`.
- `curl -r 0-16383 localhost:8091/world/tiles/basemap.pmtiles` returns
  `206` with the PMTiles magic bytes `PMTiles`.
- `pmtiles show` on both files prints sensible metadata: the bounds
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
