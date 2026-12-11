#!/bin/bash
# OSM plot registry import.
#   1. Download OSM_EXTRACT_URL into /cache, skipping a matching md5.
#   2. osm2pgsql flex into registry staging tables.
#   3. Post-process cities, buildings and POIs, and swap them in one transaction.
#   4. Sample Terrarium elevation and write slope / buildable.
#   5. Analyze, grant select to terra_app, and print the JSON summary.
set -euo pipefail
cd "$(dirname "$0")"

: "${DATABASE_URL:?DATABASE_URL is required}"
: "${OSM_EXTRACT_URL:?OSM_EXTRACT_URL is required}"

mkdir -p /cache /tilecache/terrarium /tmp/registry-work
eval "$(python3 -m registry_import.pgpass)"

python3 -m registry_import.download
python3 -m registry_import.poi_keys --out /tmp/registry-work/poi_keys.txt
export POI_KEYS_FILE=/tmp/registry-work/poi_keys.txt

python3 -m registry_import.osm2pgsql
python3 -m registry_import.post
python3 -m registry_import.slope
python3 -m registry_import.finish
