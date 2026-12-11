# Registry import

Builds `registry.cities`, `registry.buildings`, `registry.pois`, and
`registry.import_meta` from an OSM PBF. Plot ids are the OSM ids (`w` way,
`r` relation). A re-run swaps the three tables in one transaction. The
`game` schema is never written.

The compose service is `registry-import` on profile `world`. It reads
`DATABASE_URL_REGISTRY`, `OSM_EXTRACT_URL`, and `OSM_EXTRACT_NAME` from
`.env`. `config/` is mounted at `/config`.

## Full import (Hungary)

This downloads the Geofabrik Hungary extract (hundreds of megabytes) and
replaces the registry tables. It does not build map tiles.

```sh
docker compose --profile world up -d --build registry-import
docker compose wait registry-import
```

`make world` also starts `mapbuild`. Use the two commands above when only
the registry should be imported.

A finished run prints one JSON line with event `summary`: building count,
buildings with a category, civic buildings, matched and unmatched POIs,
cities, buildings without a city, and seconds per phase (`download`,
`osm2pgsql`, `post`, `slope`, `indexes`).

## Another extract

Override the URL and the cache name. The name is the file stem in the
`osmcache` volume (`/cache/<name>.osm.pbf`), so a CI extract does not
overwrite a Hungary download.

Monaco is small enough for a smoke run:

```sh
docker compose --profile world run --rm \
  -e OSM_EXTRACT_URL=https://download.geofabrik.de/europe/monaco-latest.osm.pbf \
  -e OSM_EXTRACT_NAME=monaco \
  registry-import
```

Any Geofabrik (or other) `.osm.pbf` works the same way. The importer also
fetches `<url>.md5` and skips the download when the cached file matches.
Set `OSM2PGSQL_CACHE` (megabytes, default 512) and `OSM2PGSQL_NUMPROC`
(default 2) when the extract is large. Leave `OSM_FLAT_NODES` unset for a
country extract: the node ids are sparse and a flat node file would be
about 100 GB.

## Time and disk

Figures are for a laptop, after the image is built. The image itself
downloads timezone-boundary-builder release `2026f` once at build time
(the with-oceans GeoJSON, tens of megabytes compressed).

| Piece | Hungary | Monaco |
| --- | --- | --- |
| PBF in `osmcache` | about 400 MB | about 1 MB |
| Postgres while osm2pgsql runs | a few GB, slim tables dropped at the end | tens of MB |
| Final registry tables | a few GB (about 3 million buildings) | a few MB |
| Terrarium cache in `tilecache` | about 1 GB of z14 PNGs | a handful of tiles |

Hungary osm2pgsql is often 15–40 minutes with the default 512 MB cache.
Slope sampling is written to finish the same extract in under 20 minutes:
numpy, server-side cursors, and at most 8 tile fetches at once. A Monaco
run is a few minutes, most of it the download and timezone load.

## What the import decides

Business categories are read from `/config/businesses.yaml`
(`categories.*.osm`) at runtime. There is no second copy of that map.
When one OSM tag is listed under two categories, the better rank wins.

Primary category on a building, highest rank first: hotel, groceries,
restaurant, cafe, bar, then the other categories alphabetically.

Civic kinds are a fixed table in `registry_import/civic.py`. Kindergarten
and college stay distinct. A matched civic kind makes the building
`kind = civic`, including bank and clinic.

| civic_kind | OSM tags |
| --- | --- |
| school | `amenity=school`, `office=educational_institution` |
| kindergarten | `amenity=kindergarten` |
| university | `amenity=university` |
| college | `amenity=college` |
| hospital | `amenity=hospital` |
| clinic | `amenity=clinic`, `doctors`, `dentist` |
| bank | `amenity=bank` |
| police | `amenity=police` |
| fire_station | `amenity=fire_station` |
| townhall | `amenity=townhall`, `office=government` |
| place_of_worship | `amenity=place_of_worship` |
| library | `amenity=library` |
| museum | `tourism=museum` |
| post_office | `amenity=post_office` |

Building tags map to the same kinds when no civic POI matched:
`school`, `university`, `college`, `kindergarten`, `hospital`, `clinic`,
`church` / `chapel` / `cathedral` / `mosque` / `synagogue` / `temple` /
`shrine` / `religious` (place of worship), `library`, `museum`, `police`,
`fire_station`, `townhall` / `government` / `civic` / `public`, `bank`,
`post_office`.

Kind, first match wins:

- civic, when a civic kind is set
- commercial, when business POIs matched and the building tag is
  `commercial`, `retail`, `supermarket`, or `kiosk`, or the landuse is
  `commercial` or `retail`
- mixed, when business POIs matched a residential building or residential landuse
- residential, for `apartments`, `house`, `residential`, `detached`, `terrace`, or residential landuse
- industrial, for `building=industrial` or `landuse=industrial`
- other, including `building=yes` or `building=hotel` that only has a business POI

`buildable` is true when `slope_deg` is at most `max_build_slope_deg`
from `/config/rules.yaml` (8 when that file is absent) and the centroid
is not in water. Slope uses AWS Terrarium z14 tiles cached at
`/tilecache/terrarium/14/{x}/{y}.png`.

Cities are admin_level 8 relations, plus a level 6 or 7 that contains a
level 9 district and no level 8 (Budapest), plus level 7 where the
containing country has no level 8. `country` is the containing level-2
`ISO3166-1`, or `XX` when that tag is missing. `tz` is the bundled
timezone polygon under the city's point on surface, or `UTC` when the
dataset has no polygon.

`registry.import_meta` records `extract`, `extract_url`, `md5`,
`osm_timestamp`, `bbox` (`w,s,e,n` of the building extent), `built_at`,
the summary counts, and `phases`.
