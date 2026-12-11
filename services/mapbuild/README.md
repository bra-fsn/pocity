# mapbuild

Builds an OpenMapTiles basemap with Planetiler and uploads
`tiles/basemap-<sha256[:16]>.pmtiles` (content-addressed, immutable, cached for a year) plus `tiles/manifest.json` to the `terra-world`
bucket. Elevation is not in the archive. The edge serves the whole planet
from the Terrarium read-through cache at `/world/terrain/{z}/{x}/{y}.png`
(z0–14). This job does not download those tiles.

The image is Planetiler **0.10.2** (Java 21) and the `pmtiles` CLI **1.31.2**.
Planetiler 0.11+ needs Java 25, which this image does not use.

## Run

The compose service is on the `world` profile. From the repo root, with the
stack already up:

```bash
docker compose --profile world run --rm mapbuild
```

That uses `OSM_EXTRACT_URL` and `OSM_EXTRACT_NAME` from `.env` (Hungary by
default). The container reads `S3_ENDPOINT`, `S3_REGION`,
`S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY`, `S3_FORCE_PATH_STYLE`, and
`S3_BUCKET_WORLD`. Addressing is path-style when `S3_FORCE_PATH_STYLE` is
true.

Elevation is global through the edge cache; there is no terrain build.

A second run with the same extract checksum and the same Planetiler version
exits without rebuilding, as long as the archive named by the manifest (`basemap.key`) is still in
the bucket. The manifest is written only after the archive upload finishes.

## Another extract

Set the extract URL and a short name, then run the same container. Nothing
in the build assumes Hungary. Geofabrik country and city extracts use the
same layout; the planet file uses the URL below.

```bash
docker compose --profile world run --rm \
  -e OSM_EXTRACT_URL=https://download.geofabrik.de/europe/monaco-latest.osm.pbf \
  -e OSM_EXTRACT_NAME=monaco \
  mapbuild
```

The PBF is stored on the `osmcache` volume at:

```text
/cache/osm/<basename of OSM_EXTRACT_URL>
/cache/osm/<basename>.md5
/cache/osm/<basename>.url
```

The registry import should use that same path so the extract is downloaded
once. A download goes to a temporary file and is renamed only after the
checksum matches the publisher's `.md5` (or, if the publisher has none,
after a local hash is stored). Planetiler's Natural Earth, water polygons,
and lake centrelines are cached under `/cache/planetiler/`.

`JAVA_OPTS` is the JVM heap. The default is `-Xmx4g`, which is enough for
Monaco and for a country extract on a laptop. `PLANETILER_ARGS` is a
space-separated list of extra Planetiler flags, appended after the ones
this job always sets:

```text
--download --force --osm-path=... --output=/out/basemap.pmtiles
--languages=en,hu,de,es,fr,pt,ja --transliterate=true
```

`--languages` keeps `name:xx` (and the OpenMapTiles `name_xx` fields) for
English, Hungarian, German, Spanish, French, Portuguese, and Japanese.
`--transliterate=true` keeps `name:latin`. The archive uses the OpenMapTiles
layer names the client already reads: `building` (with `render_height`),
`transportation`, `water`, `landuse`, `landcover`, `park`, `place`, `poi`,
`boundary`, `housenumber`, `transportation_name`, `water_name`, `waterway`.

If `/out` is not a volume mount, the entrypoint symlinks it to
`/cache/mapbuild-out` on `osmcache`. A planet build needs that disk.

## Time and size

Figures below are for Planetiler 0.10.2. The first run also downloads the
shared OpenMapTiles sources (about 1.4 GB: water polygons and Natural Earth)
into `osmcache`. Later extracts reuse them. Monaco was measured on this
laptop; Hungary and the planet were not run here.

| Extract | Input | Heap | Time | Archive |
|---|---|---|---|---|
| Monaco | 708 KB | default `-Xmx4g` (1 GB is enough) | 2 min 31 s the first time on this laptop. Most of that is the shared Natural Earth and water download; the OSM pass and the archive write were about 16 s. The same checksum skipped in a few seconds | 386 KB |
| Hungary | a few hundred MB | default `-Xmx4g` | on the order of 10–40 minutes on a laptop, after the shared sources are cached | on the order of 1–3 GB |
| Planet | about 80 GB | see below | a few hours on 16 cores | about 80–120 GB |

Hungary is the laptop default (`make world`, or `docker compose --profile world run --rm mapbuild` with the `.env` URL). Do not start it while other jobs are using the machine.

## Planet

Same image, same script. Use a machine with **16 cores, 128 GB RAM, and
about 1 TB of SSD**. Planetiler's own planet notes ask for at least 10×
the `.osm.pbf` size in disk and at least 0.5× its size in RAM when the
node cache is memory-mapped. An ~80 GB planet file therefore wants hundreds
of GB of disk (the PBF, the sources, the temporary node map, and an
80–120 GB PMTiles archive). 64 GB RAM can run it with the mmap settings
below; 128 GB is the comfortable size. Give `/out` a volume, or leave it
unmounted so the archive lands on `osmcache`.

```bash
docker compose --profile world run --rm \
  -e OSM_EXTRACT_URL=https://planet.openstreetmap.org/pbf/planet-latest.osm.pbf \
  -e OSM_EXTRACT_NAME=planet \
  -e JAVA_OPTS="-Xmx20g -XX:MaxHeapFreeRatio=40" \
  -e PLANETILER_ARGS="--nodemap-type=sparsearray --nodemap-storage=mmap --storage=mmap --download-threads=10 --download-chunk-size-mb=1000" \
  mapbuild
```

`--nodemap-storage` is the node-location map. `--storage` is the temporary
feature storage. Both default to `mmap`, which is what a 64–128 GB machine
should use. On a machine with at least 1.5× the PBF size in RAM (around
160 GB for an 80 GB planet), keep that cache in memory instead:

```text
JAVA_OPTS="-Xmx100g -XX:MaxHeapFreeRatio=40"
PLANETILER_ARGS="--nodemap-type=array --nodemap-storage=ram --storage=ram --download-threads=10 --download-chunk-size-mb=1000"
```

Optional `--fetch-wikidata` adds translated names beyond the OSM `name:xx`
tags. Optional `--building-merge-z13=false` skips merging buildings at z13
and saves about an hour on 16 cores; the default matches OpenMapTiles, so
leave it on unless that cost matters.

The upload is S3 multipart, 64 MiB parts (under the 10 000-part cap past
600 GB). `Content-Type` is `application/vnd.pmtiles` and `Cache-Control` is
`public, max-age=86400`. `tiles/manifest.json` is written after the archive,
with `Cache-Control: max-age=300`.

## Manifest

`tiles/manifest.json` looks like this. `extract_md5`, `planetiler`, and the
`basemap` size fields are how a re-run decides to skip. `terrain` describes
the edge cache; there is no terrain object in the bucket.

```json
{
  "extract": "monaco",
  "built_at": "2026-12-10T22:00:00Z",
  "bbox": [7.40, 43.72, 7.45, 43.75],
  "basemap": {"minzoom": 0, "maxzoom": 14, "bytes": 0, "sha256": "…"},
  "terrain": {
    "encoding": "terrarium",
    "minzoom": 0,
    "maxzoom": 14,
    "tiles": "/world/terrain/{z}/{x}/{y}.png",
    "sources": ["SRTM", "GMTED2010", "ETOPO1"]
  },
  "extract_url": "https://download.geofabrik.de/europe/monaco-latest.osm.pbf",
  "extract_md5": "…",
  "planetiler": "0.10.2"
}
```

## Licences

- **Basemap.** OpenStreetMap data is © OpenStreetMap contributors, licensed
  under the [ODbL](https://www.openstreetmap.org/copyright). Keep that
  attribution on the map. The water polygons are derived from OpenStreetMap
  and use the same licence. Natural Earth is public domain. The tile schema
  is [OpenMapTiles](https://openmaptiles.org/).
- **Terrain.** Not packed by this job. The tiles behind
  `/world/terrain/{z}/{x}/{y}.png` are [AWS Terrain Tiles](https://registry.opendata.aws/terrain-tiles/)
  in Terrarium RGB, built from **SRTM**, **GMTED2010**, and **ETOPO1**.
