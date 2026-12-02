FROM nginx:1.27-alpine

# Terrain is streamed at runtime through the nginx proxy. These files are the
# client and the Natural Earth water layers, baked in so the image does not
# depend on a CDN once it is running.
RUN apk add --no-cache curl ca-certificates \
    && mkdir -p /usr/share/nginx/html/data \
                /usr/share/nginx/html/js/vendor \
                /var/cache/nginx/tiles \
    && curl -fsSL --retry 3 -o /usr/share/nginx/html/js/vendor/three.module.js \
        https://cdn.jsdelivr.net/npm/three@0.170.0/build/three.module.js \
    && curl -fsSL --retry 3 -o /usr/share/nginx/html/data/rivers.geojson \
        https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_50m_rivers_lake_centerlines.geojson \
    && curl -fsSL --retry 3 -o /usr/share/nginx/html/data/lakes.geojson \
        https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_50m_lakes.geojson \
    && curl -fsSL --retry 3 -o /usr/share/nginx/html/data/marine.geojson \
        https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_50m_geography_marine_polys.geojson \
    && chown -R nginx:nginx /var/cache/nginx/tiles

COPY nginx.conf /etc/nginx/nginx.conf
COPY web /usr/share/nginx/html

EXPOSE 80
