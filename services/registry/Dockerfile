# Python 3.12, plus osm2pgsql from Debian bookworm-backports (2.1, above 1.11).
# Timezone polygons are pinned at build time from timezone-boundary-builder.
FROM python:3.12-slim-bookworm

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates \
        curl \
        gdal-bin \
        osmium-tool \
        postgresql-client \
        unzip \
    && echo "deb http://deb.debian.org/debian bookworm-backports main" \
        > /etc/apt/sources.list.d/backports.list \
    && apt-get update \
    && apt-get install -y --no-install-recommends -t bookworm-backports osm2pgsql \
    && rm -rf /var/lib/apt/lists/*

ARG TZ_BOUNDARY_VERSION=2026f
ARG TZ_BOUNDARY_URL=https://github.com/evansiroky/timezone-boundary-builder/releases/download/2026f/timezones-with-oceans.geojson.zip
RUN mkdir -p /usr/share/terrastead /tmp/tz \
    && curl -fsSL -o /tmp/tz.zip "$TZ_BOUNDARY_URL" \
    && unzip -q /tmp/tz.zip -d /tmp/tz \
    && src="$(find /tmp/tz -type f \( -name '*.geojson' -o -name '*.json' \) | head -n 1)" \
    && test -n "$src" \
    && ogr2ogr -f GPKG /usr/share/terrastead/timezones.gpkg "$src" \
        -nln timezones -nlt PROMOTE_TO_MULTI -t_srs EPSG:4326 \
    && rm -rf /tmp/tz /tmp/tz.zip \
    && echo "$TZ_BOUNDARY_VERSION" > /usr/share/terrastead/tz-version.txt

WORKDIR /app
COPY requirements.txt /app/requirements.txt
RUN pip install --no-cache-dir -r /app/requirements.txt
COPY registry.lua post.sql run.sh /app/
COPY registry_import /app/registry_import
RUN chmod +x /app/run.sh \
    && osm2pgsql --version \
    && useradd --system --uid 10001 --home-dir /nonexistent --shell /usr/sbin/nologin terra \
    && mkdir -p /cache /tilecache /tmp/registry-work \
    && chown 10001:10001 /cache /tilecache /tmp/registry-work

ENV PYTHONUNBUFFERED=1 \
    TZ_GPKG=/usr/share/terrastead/timezones.gpkg \
    TZ_BOUNDARY_VERSION=2026f \
    TILECACHE=/tilecache \
    OSMCACHEDIR=/cache \
    REGISTRY_WORK=/tmp/registry-work

# Non-root. New named volumes inherit /cache and /tilecache ownership; an
# existing root-owned volume needs `chown -R 10001` once.
USER 10001
ENTRYPOINT ["/app/run.sh"]
