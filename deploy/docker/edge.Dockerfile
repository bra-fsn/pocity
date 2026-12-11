FROM nginx:1.27.5-alpine

# Terrain is streamed at runtime through the nginx proxy. These files are the
# client and the Natural Earth water layers, baked in so the image does not
# depend on a CDN once it is running.
ARG NE_COMMIT=ca96624a56bd078437bca8184e78163e5039ad19
ARG THREE_SHA256=ce1fa418de16a19495a9f72495580e3015d7745c296d3ce0485897f902ddedfb
ARG NE_RIVERS_SHA256=f286e0ce978fde999ca2d7a78c764be08542e19b63cded52b05c12d5173ccc51
ARG NE_LAKES_SHA256=d350b75978b26fe839b797c2c529b2fb8f47fb3983c03f4964e36d5df9378a52
ARG NE_MARINE_SHA256=6fe58083e0cc5c7fad9e396970e28a8580bbd8770cfa4d1d7b5a34423e912f97

# Natural Earth is pinned to a commit and every download is checksummed.
RUN apk add --no-cache curl ca-certificates \
    && mkdir -p /usr/share/nginx/data \
                /usr/share/nginx/vendor \
                /var/cache/nginx/tiles \
                /var/cache/nginx/terrain \
                /var/cache/nginx/world \
    && ne="https://raw.githubusercontent.com/nvkelso/natural-earth-vector/${NE_COMMIT}/geojson" \
    && curl -fsSL --retry 3 -o /usr/share/nginx/vendor/three.module.js \
        https://cdn.jsdelivr.net/npm/three@0.170.0/build/three.module.js \
    && curl -fsSL --retry 3 -o /usr/share/nginx/data/rivers.geojson "${ne}/ne_50m_rivers_lake_centerlines.geojson" \
    && curl -fsSL --retry 3 -o /usr/share/nginx/data/lakes.geojson "${ne}/ne_50m_lakes.geojson" \
    && curl -fsSL --retry 3 -o /usr/share/nginx/data/marine.geojson "${ne}/ne_50m_geography_marine_polys.geojson" \
    && printf '%s  %s\n' \
        "${THREE_SHA256}" /usr/share/nginx/vendor/three.module.js \
        "${NE_RIVERS_SHA256}" /usr/share/nginx/data/rivers.geojson \
        "${NE_LAKES_SHA256}" /usr/share/nginx/data/lakes.geojson \
        "${NE_MARINE_SHA256}" /usr/share/nginx/data/marine.geojson \
        | sha256sum -c - \
    && chown -R nginx:nginx /var/cache/nginx

COPY deploy/local/nginx/nginx.conf /etc/nginx/nginx.conf
COPY deploy/local/nginx/default.conf.template /etc/nginx/templates/default.conf.template
# Defaults for the compose stack; Kubernetes overrides them (kube-dns, services).
ENV NGINX_RESOLVER=127.0.0.11 \
    API_UPSTREAM=api:8080 \
    RT_UPSTREAM=rt:8081 \
    ADMIN_UPSTREAM=admin:8082 \
    GRAFANA_UPSTREAM=grafana:3000 \
    S3_UPSTREAM=floci:4566 \
    S3_BUCKET_WORLD=terra-world \
    BUSINESS_HOST=business.invalid
COPY web /usr/share/nginx/html

EXPOSE 80
