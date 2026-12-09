# Pocket City — Isometric Earth

A raised-relief world map. The camera is a true isometric (orthographic, equal-axis) view: drag to travel, scroll to zoom, and keep going east or west — the world wraps. Oceans, trenches, and land use real elevation; rivers, lakes, and named seas are drawn on top.

This proof of concept is Three.js in the browser, because a GPU terrain client is the shortest path to a map you can actually fly. The page is static files behind nginx. A later version can move the tile and mesh pipeline into Rust without changing the map.

## Run

Docker only — nothing is installed on the host.

```bash
make
```

Then open http://localhost:8091. `web/` is bind-mounted, so edits show on reload; `nginx.conf` changes need `docker compose up -d --build`. Stop the server with Ctrl-C, or `make down` from another shell.

`PORT=8090 make` serves on another host port. The first launch builds an image that downloads Three.js and the Natural Earth water layers, then proxies elevation tiles from AWS Open Data (cached inside the container).

## Controls

- Drag, or the arrow keys, to pan. Scrolling past 180° brings you back in from the other side.
- Scroll, the slider, or `+` / `-` to zoom. Double-click zooms in on a point.
- The compass, or `R`, turns the view by a quarter.
- The place list flies to oceans, rivers, ranges, and one canyon.

The readout under the title is the real elevation at the center of the view. “Relief ×N” is how many times the vertical scale is stretched compared with the ground, so mountains and trenches stay visible from orbit and settle toward true scale as you zoom in.

## Data

- Terrain and bathymetry: [AWS Terrain Tiles](https://registry.opendata.aws/terrain-tiles/) (Terrarium RGB), from GMTED2010, ETOPO1, and SRTM.
- Rivers, lakes, and marine names: [Natural Earth](https://www.naturalearthdata.com/) 1:50m, public domain.
