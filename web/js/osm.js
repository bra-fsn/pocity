import * as THREE from "/js/vendor/three.module.js";
import {
  latFromMercatorY,
  latToTileY,
  lonToTileX,
  mercatorY,
  wrapLon,
} from "./coords.js";

// Streets and building footprints only appear once the view is a neighborhood.
// Wider views would ask Overpass for a whole city.
const MIN_ZOOM = 15.15;
const NUMBER_ZOOM = 15.8;
const MAX_SPAN = 0.045;

const SKIP_ROAD = new Set([
  "proposed", "construction", "abandoned", "razed", "raceway",
  "platform", "corridor", "elevator", "escape", "bus_guideway", "rest_area",
]);

const WIDTH_M = {
  motorway: 18, motorway_link: 10,
  trunk: 14, trunk_link: 8,
  primary: 12, primary_link: 7,
  secondary: 9, secondary_link: 6,
  tertiary: 7.5, tertiary_link: 5.5,
  unclassified: 6, residential: 6.2, living_street: 5.2,
  pedestrian: 5, service: 3.2,
  footway: 1.7, path: 1.5, cycleway: 1.8, track: 2.6, steps: 1.5, bridleway: 1.6,
};

const UNNAMED = new Set(["footway", "path", "steps", "cycleway", "service", "track", "bridleway"]);

const buildingMat = new THREE.MeshBasicMaterial({
  color: 0xf3eee6,
  polygonOffset: true,
  polygonOffsetFactor: -2,
  polygonOffsetUnits: -2,
});
const casingMat = new THREE.MeshBasicMaterial({
  color: 0xd4cdc2,
  side: THREE.DoubleSide,
});
const roadMat = new THREE.MeshBasicMaterial({
  color: 0xfbfaf6,
  side: THREE.DoubleSide,
  polygonOffset: true,
  polygonOffsetFactor: -1,
  polygonOffsetUnits: -1,
});
const pathMat = new THREE.MeshBasicMaterial({
  color: 0xe6e1d6,
  side: THREE.DoubleSide,
});
const outlineMat = new THREE.LineBasicMaterial({ color: 0xb7aea0 });

function unwrap(coords) {
  const out = [];
  if (!coords.length) return out;
  let prev = coords[0][0];
  let shift = 0;
  for (const c of coords) {
    let lon = c[0] + shift;
    while (lon - prev > 180) {
      lon -= 360;
      shift -= 360;
    }
    while (prev - lon > 180) {
      lon += 360;
      shift += 360;
    }
    out.push([lon, c[1]]);
    prev = lon;
  }
  return out;
}

function toShape(ring, n, ox, oz) {
  const pts = unwrap(ring).map(([lon, lat]) => new THREE.Vector2(
    ((lon + 180) / 360) * n - ox,
    -mercatorY(lat) * n + oz,
  ));
  if (pts.length > 1 && pts[0].distanceTo(pts[pts.length - 1]) < 1e-6) pts.pop();
  if (pts.length < 3) return null;
  if (THREE.ShapeUtils.isClockWise(pts)) pts.reverse();
  return new THREE.Shape(pts);
}

function groundY(terrain, lon, lat, lift) {
  return (Math.max(0, terrain.sample(wrapLon(lon), lat)) + lift) / 9000;
}

function appendRibbon(positions, pts, width, yOf) {
  if (pts.length < 2) return;
  const left = [];
  const right = [];
  for (let i = 0; i < pts.length; i++) {
    const a = pts[Math.max(0, i - 1)];
    const b = pts[Math.min(pts.length - 1, i + 1)];
    let dx = b.x - a.x;
    let dz = b.z - a.z;
    const len = Math.hypot(dx, dz) || 1;
    dx /= len;
    dz /= len;
    const y = yOf(pts[i]);
    left.push([pts[i].x - dz * width * 0.5, y, pts[i].z + dx * width * 0.5]);
    right.push([pts[i].x + dz * width * 0.5, y, pts[i].z - dx * width * 0.5]);
  }
  for (let i = 0; i < pts.length - 1; i++) {
    const jump = Math.hypot(pts[i + 1].x - pts[i].x, pts[i + 1].z - pts[i].z);
    if (jump > 0.4) continue;
    const L0 = left[i];
    const R0 = right[i];
    const L1 = left[i + 1];
    const R1 = right[i + 1];
    positions.push(...L0, ...R0, ...L1, ...R0, ...R1, ...L1);
  }
}

function meshFrom(positions, material, order) {
  const geo = new THREE.BufferGeometry();
  geo.setAttribute("position", new THREE.Float32BufferAttribute(positions, 3));
  const mesh = new THREE.Mesh(geo, material);
  mesh.renderOrder = order;
  mesh.frustumCulled = false;
  return mesh;
}

function linesFrom(positions) {
  const geo = new THREE.BufferGeometry();
  geo.setAttribute("position", new THREE.Float32BufferAttribute(positions, 3));
  const lines = new THREE.LineSegments(geo, outlineMat);
  lines.renderOrder = 9;
  lines.frustumCulled = false;
  return lines;
}

function labelTexture(text, style) {
  const size = style.size;
  const measure = document.createElement("canvas").getContext("2d");
  const font = `${style.italic ? "italic " : ""}${size}px "Avenir Next", "Segoe UI", sans-serif`;
  measure.font = font;
  const w = Math.ceil(measure.measureText(text).width) + size * 0.8;
  const h = Math.ceil(size * 1.55);
  const canvas = document.createElement("canvas");
  canvas.width = w * 2;
  canvas.height = h * 2;
  const ctx = canvas.getContext("2d");
  ctx.scale(2, 2);
  ctx.font = font;
  ctx.textBaseline = "middle";
  ctx.lineJoin = "round";
  ctx.lineWidth = Math.max(3, size / 4.5);
  ctx.strokeStyle = style.halo;
  ctx.strokeText(text, size * 0.3, h / 2);
  ctx.fillStyle = style.fill;
  ctx.fillText(text, size * 0.3, h / 2);
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  return { tex, aspect: w / h };
}

const STYLES = {
  street: { size: 15, italic: true, fill: "#2f3844", halo: "rgba(255, 252, 246, 0.92)" },
  number: { size: 12, italic: false, fill: "#3f3a34", halo: "rgba(255, 252, 246, 0.9)" },
};

function viewBounds(state) {
  const n = 2 ** state.dataZoom;
  const reach = Math.hypot(
    (state.orthoSize / 2) * Math.sqrt(3),
    (state.orthoSize / 2) * state.aspect,
  );
  const pad = reach * 0.28;
  const dLon = ((reach + pad) / n) * 360;
  const south = latFromMercatorY(Math.min(0.999, (state.cy + reach + pad) / n));
  const north = latFromMercatorY(Math.max(0.001, (state.cy - reach - pad) / n));
  return {
    south: Math.min(south, north),
    north: Math.max(south, north),
    west: state.lon - dLon,
    east: state.lon + dLon,
  };
}

function quantKey(b) {
  const step = 0.0018;
  const q = (v) => (Math.round(v / step) * step).toFixed(4);
  return [q(b.south), q(b.west), q(b.north), q(b.east)].join(",");
}

function needsFetch(have, bounds) {
  if (!have) return true;
  const span = bounds.east - bounds.west;
  if (span > have.span * 1.22) return true;
  const cx = (bounds.west + bounds.east) / 2;
  const cy = (bounds.south + bounds.north) / 2;
  const mx = (have.east - have.west) * 0.2;
  const my = (have.north - have.south) * 0.2;
  return cx < have.west + mx || cx > have.east - mx || cy < have.south + my || cy > have.north - my;
}

function parseElements(elements) {
  const buildings = [];
  const roads = [];
  for (const el of elements) {
    const tags = el.tags || {};
    const geom = el.geometry;
    if (!geom || geom.length < 2) continue;
    const line = geom.map((p) => [p.lon, p.lat]);
    if (tags.building && tags.building !== "no") {
      if (line.length >= 3) {
        buildings.push({
          ring: line,
          number: tags["addr:housenumber"] || "",
        });
      }
    } else if (tags.highway && !SKIP_ROAD.has(tags.highway)) {
      roads.push({
        line,
        name: tags.name || "",
        kind: tags.highway,
        width: WIDTH_M[tags.highway] || 4.5,
      });
    }
  }
  return { buildings, roads };
}

export function createOsm(scene) {
  const root = new THREE.Group();
  scene.add(root);
  const labelRoot = new THREE.Group();
  scene.add(labelRoot);

  let buildingsMesh = null;
  let casingMesh = null;
  let roadMesh = null;
  let pathMesh = null;
  let outline = null;

  let parsed = null;
  let have = null;
  let origin = null;
  let builtZ = -1;
  let appliedRev = -1;
  let fetching = false;
  let error = "";
  let timer = 0;
  let revTimer = 0;
  let requestId = 0;
  let pendingKey = "";
  let failedKey = "";
  let active = false;
  const textures = new Map();
  const sprites = new Map();

  function clearMeshes() {
    for (const obj of [buildingsMesh, casingMesh, roadMesh, pathMesh, outline]) {
      if (!obj) continue;
      root.remove(obj);
      obj.geometry.dispose();
    }
    buildingsMesh = casingMesh = roadMesh = pathMesh = outline = null;
  }

  function projectPoint(lon, lat, n, ox, oz) {
    return {
      lon: wrapLon(lon),
      lat,
      x: ((lon + 180) / 360) * n - ox,
      z: mercatorY(lat) * n - oz,
    };
  }

  function rebuild(state, terrain) {
    clearMeshes();
    if (!parsed) return;
    const z = state.dataZoom;
    const n = 2 ** z;
    origin = {
      lon: state.lon,
      lat: state.lat,
      x: lonToTileX(state.lon, z),
      z: latToTileY(state.lat, z),
    };
    const metersPerTile = (40075016.686 * Math.cos((state.lat * Math.PI) / 180)) / n;
    const roofs = [];
    const edges = [];

    for (const building of parsed.buildings) {
      let shape;
      try {
        shape = toShape(building.ring, n, origin.x, origin.z);
        if (!shape) continue;
        const geo = new THREE.ShapeGeometry(shape);
        geo.rotateX(-Math.PI / 2);
        const pos = geo.attributes.position;
        const index = geo.index;
        const ring = unwrap(building.ring);
        const pushVertex = (vi) => {
          const x = pos.getX(vi);
          const zz = pos.getZ(vi);
          const lon = ((x + origin.x) / n) * 360 - 180;
          const lat = latFromMercatorY(Math.min(0.999999, Math.max(0, (zz + origin.z) / n)));
          roofs.push(x, groundY(terrain, lon, lat, 2.4), zz);
        };
        if (index) {
          for (let i = 0; i < index.count; i++) pushVertex(index.getX(i));
        } else {
          for (let i = 0; i < pos.count; i++) pushVertex(i);
        }
        geo.dispose();
        for (let i = 0; i < ring.length - 1; i++) {
          const a = projectPoint(ring[i][0], ring[i][1], n, origin.x, origin.z);
          const b = projectPoint(ring[i + 1][0], ring[i + 1][1], n, origin.x, origin.z);
          edges.push(a.x, groundY(terrain, a.lon, a.lat, 3.1), a.z);
          edges.push(b.x, groundY(terrain, b.lon, b.lat, 3.1), b.z);
        }
      } catch {
        // A broken ring should not drop the rest of the block.
      }
    }

    const casings = [];
    const fills = [];
    const paths = [];
    for (const road of parsed.roads) {
      const pts = unwrap(road.line).map(([lon, lat]) => projectPoint(lon, lat, n, origin.x, origin.z));
      const width = road.width / metersPerTile;
      const thin = UNNAMED.has(road.kind);
      const target = thin ? paths : fills;
      if (!thin) appendRibbon(casings, pts, width * 1.55, (p) => groundY(terrain, p.lon, p.lat, 1.1));
      appendRibbon(target, pts, width, (p) => groundY(terrain, p.lon, p.lat, thin ? 1.5 : 1.7));
    }

    if (casings.length) {
      casingMesh = meshFrom(casings, casingMat, 6);
      root.add(casingMesh);
    }
    if (fills.length) {
      roadMesh = meshFrom(fills, roadMat, 7);
      root.add(roadMesh);
    }
    if (paths.length) {
      pathMesh = meshFrom(paths, pathMat, 7);
      root.add(pathMesh);
    }
    if (roofs.length) {
      buildingsMesh = meshFrom(roofs, buildingMat, 8);
      root.add(buildingsMesh);
    }
    if (edges.length) {
      outline = linesFrom(edges);
      root.add(outline);
    }
    builtZ = z;
  }

  function textureFor(text, kind) {
    const key = kind + ":" + text;
    let found = textures.get(key);
    if (!found) {
      found = labelTexture(text, STYLES[kind]);
      textures.set(key, found);
    }
    return found;
  }

  function placeLabels(state, terrain) {
    const wanted = new Map();
    if (parsed && state.zoom >= MIN_ZOOM) {
      if (state.zoom >= NUMBER_ZOOM) {
        for (const building of parsed.buildings) {
          if (!building.number) continue;
          let sx = 0;
          let sy = 0;
          const ring = building.ring;
          const count = ring.length > 1 && ring[0][0] === ring[ring.length - 1][0]
            && ring[0][1] === ring[ring.length - 1][1]
            ? ring.length - 1
            : ring.length;
          for (let i = 0; i < count; i++) {
            sx += ring[i][0];
            sy += ring[i][1];
          }
          const lon = wrapLon(sx / count);
          const lat = sy / count;
          wanted.set(`n:${building.number}:${lon.toFixed(5)}:${lat.toFixed(5)}`, {
            text: building.number, kind: "number", lon, lat,
          });
        }
      }
      const names = new Map();
      for (const road of parsed.roads) {
        if (!road.name || UNNAMED.has(road.kind)) continue;
        let best = null;
        let bestD = Infinity;
        for (const [lon, lat] of road.line) {
          const d = (lon - state.lon) ** 2 + (lat - state.lat) ** 2;
          if (d < bestD) {
            bestD = d;
            best = [lon, lat];
          }
        }
        if (!best) continue;
        const prev = names.get(road.name);
        if (!prev || bestD < prev.d) names.set(road.name, { d: bestD, lon: best[0], lat: best[1] });
      }
      for (const [name, spot] of names) {
        wanted.set("s:" + name, { text: name, kind: "street", lon: wrapLon(spot.lon), lat: spot.lat });
      }
    }

    const world = 2 ** state.dataZoom;
    const reach = Math.hypot(
      (state.orthoSize / 2) * Math.sqrt(3),
      (state.orthoSize / 2) * state.aspect,
    ) * 1.05;
    const px = state.orthoSize / Math.max(1, state.canvasHeight);

    for (const [key, sprite] of sprites) {
      if (!wanted.has(key)) sprite.visible = false;
    }
    for (const [key, item] of wanted) {
      let sprite = sprites.get(key);
      if (!sprite) {
        const { tex, aspect } = textureFor(item.text, item.kind);
        const mat = new THREE.SpriteMaterial({ map: tex, transparent: true, depthWrite: false, depthTest: false });
        sprite = new THREE.Sprite(mat);
        sprite.userData.aspect = aspect;
        sprite.userData.px = STYLES[item.kind].size + 6;
        sprite.renderOrder = 12;
        labelRoot.add(sprite);
        sprites.set(key, sprite);
      }
      let x = lonToTileX(item.lon, state.dataZoom) - state.cx;
      x -= world * Math.round(x / world);
      const zz = latToTileY(item.lat, state.dataZoom) - state.cy;
      if (Math.hypot(x, zz) > reach) {
        sprite.visible = false;
        continue;
      }
      const meters = Math.max(0, terrain.sample(item.lon, item.lat));
      sprite.visible = true;
      sprite.position.set(x, (meters / 9000) * state.verticalScale + px * (item.kind === "street" ? 14 : 8), zz);
      const h = sprite.userData.px * px;
      sprite.scale.set(h * sprite.userData.aspect, h, 1);
    }
  }

  function schedule(bounds) {
    const key = quantKey(bounds);
    if (key === pendingKey || key === failedKey) return;
    pendingKey = key;
    clearTimeout(timer);
    timer = setTimeout(() => load(key, bounds), 420);
  }

  async function load(key, bounds) {
    const id = ++requestId;
    fetching = true;
    error = "";
    failedKey = "";
    const f = (v) => Number(v).toFixed(5);
    const q = `[out:json][timeout:25];(way["building"](${f(bounds.south)},${f(bounds.west)},${f(bounds.north)},${f(bounds.east)});way["highway"](${f(bounds.south)},${f(bounds.west)},${f(bounds.north)},${f(bounds.east)}););out tags geom;`;
    try {
      const res = await fetch("/osm?data=" + encodeURIComponent(q), { signal: AbortSignal.timeout(85000) });
      if (id !== requestId) return;
      if (!res.ok) throw new Error("OpenStreetMap returned " + res.status);
      const json = await res.json();
      if (id !== requestId) return;
      parsed = parseElements(json.elements || []);
      have = { ...bounds, span: bounds.east - bounds.west };
      builtZ = -1;
      fetching = false;
      if (pendingKey === key) pendingKey = "";
    } catch (err) {
      if (id !== requestId) return;
      fetching = false;
      failedKey = key;
      if (pendingKey === key) pendingKey = "";
      error = err?.name === "TimeoutError"
        ? "Streets are taking too long. Move the map to try again."
        : "Streets failed to load. Move the map to try again.";
    }
  }

  return {
    get status() {
      if (!active) return "";
      if (fetching) return "Loading streets and buildings…";
      return error;
    },
    update(state, terrain) {
      const bounds = viewBounds(state);
      const span = Math.max(bounds.east - bounds.west, bounds.north - bounds.south);
      const show = state.zoom >= MIN_ZOOM && span <= MAX_SPAN && span > 0;
      active = show;
      root.visible = show;
      labelRoot.visible = show;
      if (!show) {
        clearTimeout(timer);
        if (!fetching) pendingKey = "";
        return;
      }
      if (needsFetch(have, bounds)) schedule(bounds);
      if (parsed && state.dataZoom !== builtZ) {
        rebuild(state, terrain);
        appliedRev = terrain.revision;
      } else if (parsed && terrain.revision !== appliedRev) {
        clearTimeout(revTimer);
        revTimer = setTimeout(() => {
          builtZ = -1;
        }, 320);
      }
      if (origin && builtZ === state.dataZoom) {
        root.position.set(origin.x - state.cx, 0, origin.z - state.cy);
        root.scale.set(1, state.verticalScale, 1);
      }
      placeLabels(state, terrain);
    },
  };
}
