#!/bin/sh
# Downloads the DB-IP "IP to City Lite" mmdb (CC BY 4.0, https://db-ip.com)
# into /geoip. Skips when the file is younger than 35 days. Falls back to the
# previous month when this month's file is not published yet. Never fails:
# offline, the API answers /geo with the featured city.
set -u
dir=/geoip
out="$dir/dbip-city-lite.mmdb"

if [ -f "$out" ] && [ -z "$(find "$out" -mtime +34 2>/dev/null)" ]; then
  echo "geoip: $out is fresh, nothing to do"
  exit 0
fi

day=$(date -u +%d | sed 's/^0//')
this=$(date -u +%Y-%m)
prev=$(date -u -d "@$(( $(date -u +%s) - day * 86400 ))" +%Y-%m)

for month in "$this" "$prev"; do
  url="https://download.db-ip.com/free/dbip-city-lite-$month.mmdb.gz"
  tmp="$dir/.download.$$"
  echo "geoip: fetching $url"
  if wget -q -T 60 -O - "$url" | gunzip > "$tmp" 2>/dev/null \
     && [ "$(wc -c < "$tmp")" -gt 1000000 ]; then
    mv "$tmp" "$out"
    echo "geoip: wrote $out ($month)"
    exit 0
  fi
  rm -f "$tmp"
done
echo "geoip: download failed; keeping any existing file" >&2
exit 0
