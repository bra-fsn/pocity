import * as THREE from "/js/vendor/three.module.js";
import {
  latFromMercatorY,
  latToTileY,
  lonToTileX,
  mercatorY,
  tileXToLon,
  wrapLon,
} from "./coords.js";

const PEAKS = [
  { name: "Everest", lon: 86.925, lat: 27.988 },
  { name: "K2", lon: 76.513, lat: 35.881 },
  { name: "Denali", lon: -151.007, lat: 63.069 },
  { name: "Aconcagua", lon: -70.012, lat: -32.653 },
  { name: "Kilimanjaro", lon: 37.356, lat: -3.067 },
  { name: "Elbrus", lon: 42.445, lat: 43.355 },
  { name: "Mont Blanc", lon: 6.865, lat: 45.833 },
  { name: "Vinson", lon: -85.617, lat: -78.525 },
  { name: "Puncak Jaya", lon: 137.184, lat: -4.078 },
  { name: "Matterhorn", lon: 7.658, lat: 45.976 },
];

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

function project(lon, lat, n) {
  return {
    x: ((lon + 180) / 360) * n,
    z: mercatorY(lat) * n,
  };
}

function toVec2(ring, n) {
  const pts = unwrap(ring).map(([lon, lat]) => new THREE.Vector2(
    ((lon + 180) / 360) * n,
    -mercatorY(lat) * n,
  ));
  if (pts.length > 1 && pts[0].distanceTo(pts[pts.length - 1]) < 1e-8) pts.pop();
  return pts;
}

function makeShape(rings, n) {
  const outer = toVec2(rings[0], n);
  if (outer.length < 3) return null;
  if (THREE.ShapeUtils.isClockWise(outer)) outer.reverse();
  const shape = new THREE.Shape(outer);
  for (let h = 1; h < rings.length; h++) {
    const hole = toVec2(rings[h], n);
    if (hole.length < 3) continue;
    if (!THREE.ShapeUtils.isClockWise(hole)) hole.reverse();
    shape.holes.push(new THREE.Path(hole));
  }
  return shape;
}

function gridStep(zoom) {
  if (zoom < 3.2) return 30;
  if (zoom < 4.6) return 15;
  if (zoom < 6.3) return 5;
  if (zoom < 8.3) return 2;
  return 1;
}

function makeLabelTexture(text, style) {
  const size = style.size;
  const measure = document.createElement("canvas").getContext("2d");
  const font = `${style.italic ? "italic " : "600 "}${size}px Georgia, "Iowan Old Style", Palatino, serif`;
  measure.font = font;
  const w = Math.ceil(measure.measureText(text).width) + size;
  const h = Math.ceil(size * 1.7);
  const canvas = document.createElement("canvas");
  canvas.width = w * 2;
  canvas.height = h * 2;
  const ctx = canvas.getContext("2d");
  ctx.scale(2, 2);
  ctx.font = font;
  ctx.textBaseline = "middle";
  ctx.lineJoin = "round";
  ctx.lineWidth = Math.max(3, size / 5);
  ctx.strokeStyle = style.halo;
  ctx.strokeText(text, size * 0.35, h / 2);
  ctx.fillStyle = style.fill;
  ctx.fillText(text, size * 0.35, h / 2);
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.needsUpdate = true;
  return { tex, aspect: w / h };
}

const LABEL_STYLE = {
  ocean: { size: 22, italic: true, fill: "#f3f9ff", halo: "rgba(12, 42, 72, 0.55)" },
  sea: { size: 15, italic: true, fill: "#f4fbff", halo: "rgba(14, 48, 78, 0.5)" },
  river: { size: 13, italic: true, fill: "#102c3e", halo: "rgba(255, 252, 245, 0.82)" },
  peak: { size: 13, italic: false, fill: "#2a241c", halo: "rgba(255, 252, 245, 0.88)" },
};

export function createFeatures(scene) {
  const root = new THREE.Group();
  scene.add(root);
  const copies = [-1, 0, 1].map((wrap) => {
    const g = new THREE.Group();
    g.userData.wrap = wrap;
    root.add(g);
    return g;
  });

  const lakeMat = new THREE.MeshPhongMaterial({
    color: 0x2c86ae,
    specular: 0xc5e7f2,
    shininess: 18,
    transparent: true,
    opacity: 0.72,
    depthWrite: false,
    polygonOffset: true,
    polygonOffsetFactor: -1.5,
    polygonOffsetUnits: -1.5,
    side: THREE.DoubleSide,
  });
  const riverMat = new THREE.MeshBasicMaterial({
    color: 0x164e72,
    side: THREE.DoubleSide,
    polygonOffset: true,
    polygonOffsetFactor: -3,
    polygonOffsetUnits: -3,
  });
  const lineMat = new THREE.LineBasicMaterial({
    color: 0x243848,
    transparent: true,
    opacity: 0.33,
  });

  const lakeMeshes = [];
  const riverMeshes = [];
  const lineMeshes = [];
  for (const g of copies) {
    const lake = new THREE.Mesh(new THREE.BufferGeometry(), lakeMat);
    lake.renderOrder = 3;
    lake.frustumCulled = false;
    g.add(lake);
    lakeMeshes.push(lake);

    const river = new THREE.Mesh(new THREE.BufferGeometry(), riverMat);
    river.renderOrder = 4;
    river.frustumCulled = false;
    g.add(river);
    riverMeshes.push(river);

    const line = new THREE.LineSegments(new THREE.BufferGeometry(), lineMat);
    line.renderOrder = 4;
    line.frustumCulled = false;
    g.add(line);
    lineMeshes.push(line);
  }

  const labels = [];
  const labelGroup = new THREE.Group();
  scene.add(labelGroup);

  let rivers = [];
  let lakes = [];
  let builtZ = -1;
  let builtPx = 0;
  let builtGrat = "";
  let lakeSpans = [];
  let appliedRev = -1;
  let resampleTimer = 0;

  function assign(meshes, geo) {
    const prev = meshes[0].geometry;
    for (const m of meshes) m.geometry = geo;
    prev.dispose();
  }

  function ringHeight(ring, terrain) {
    const step = Math.max(1, Math.floor(ring.length / 28));
    const samples = [];
    for (let i = 0; i < ring.length; i += step) {
      samples.push(terrain.sample(ring[i][0], ring[i][1]));
    }
    if (!samples.length) return 0;
    samples.sort((a, b) => a - b);
    return samples[Math.min(samples.length - 1, Math.floor(samples.length * 0.72))];
  }

  function buildLakes(n, terrain) {
    const positions = [];
    const spans = [];
    for (const feature of lakes) {
      const polys = feature.geometry.type === "Polygon"
        ? [feature.geometry.coordinates]
        : feature.geometry.coordinates;
      if (!polys) continue;
      for (const rings of polys) {
        if (!rings?.[0] || rings[0].length < 4) continue;
        const shape = makeShape(rings, n);
        if (!shape) continue;
        let geo;
        try {
          geo = new THREE.ShapeGeometry(shape);
        } catch {
          continue;
        }
        geo.rotateX(-Math.PI / 2);
        const y = (ringHeight(rings[0], terrain) + 16) / 9000;
        const pos = geo.attributes.position;
        const index = geo.index;
        const start = positions.length / 3;
        if (index) {
          for (let i = 0; i < index.count; i++) {
            const v = index.getX(i);
            positions.push(pos.getX(v), y, pos.getZ(v));
          }
        } else {
          for (let i = 0; i < pos.count; i++) positions.push(pos.getX(i), y, pos.getZ(i));
        }
        const count = positions.length / 3 - start;
        if (count > 0) spans.push({ start, count, ring: rings[0] });
        geo.dispose();
      }
    }
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.Float32BufferAttribute(positions, 3));
    geo.computeVertexNormals();
    assign(lakeMeshes, geo);
    lakeSpans = spans;
  }

  function buildRivers(n, terrain, pxScale) {
    const positions = [];
    for (const feature of rivers) {
      const rank = feature.properties.scalerank ?? 6;
      const width = (rank <= 2 ? 2.7 : rank <= 4 ? 2.05 : 1.45) * pxScale;
      const lines = feature.geometry.type === "LineString"
        ? [feature.geometry.coordinates]
        : feature.geometry.coordinates;
      if (!lines) continue;
      for (const line of lines) {
        const raw = unwrap(line);
        if (raw.length < 2) continue;
        const pts = raw.map(([lon, lat]) => {
          const p = project(lon, lat, n);
          return { lon: wrapLon(lon), lat, x: p.x, z: p.z };
        });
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
          const m = Math.max(0, terrain.sample(pts[i].lon, pts[i].lat));
          const y = (m + 28) / 9000;
          left.push([pts[i].x - dz * width * 0.5, y, pts[i].z + dx * width * 0.5]);
          right.push([pts[i].x + dz * width * 0.5, y, pts[i].z - dx * width * 0.5]);
        }
        for (let i = 0; i < pts.length - 1; i++) {
          if (Math.hypot(pts[i + 1].x - pts[i].x, pts[i + 1].z - pts[i].z) > n * 0.2) continue;
          const L0 = left[i];
          const R0 = right[i];
          const L1 = left[i + 1];
          const R1 = right[i + 1];
          positions.push(...L0, ...R0, ...L1, ...R0, ...R1, ...L1);
        }
      }
    }
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.Float32BufferAttribute(positions, 3));
    assign(riverMeshes, geo);
  }

  function buildGraticule(state, terrain) {
    const step = gridStep(state.zoom);
    const n = 2 ** state.dataZoom;
    let lon0 = -180;
    let lon1 = 180;
    let lat0 = -78;
    let lat1 = 82;
    if (step <= 2) {
      const dLon = (state.halfReach / n) * 360 + step * 3;
      const north = latFromMercatorY(Math.max(0.001, (state.cy - state.halfReach) / n));
      const south = latFromMercatorY(Math.min(0.999, (state.cy + state.halfReach) / n));
      lon0 = state.lon - dLon;
      lon1 = state.lon + dLon;
      lat0 = Math.max(-78, Math.min(south, north));
      lat1 = Math.min(82, Math.max(south, north));
    }
    const sub = Math.max(step / 5, 0.2);
    const positions = [];
    const pushLine = (pts) => {
      for (let i = 0; i < pts.length - 1; i++) {
        positions.push(...pts[i], ...pts[i + 1]);
      }
    };
    const vertex = (lon, lat) => {
      const p = project(lon, lat, n);
      const m = Math.max(0, terrain.sample(wrapLon(lon), lat));
      return [p.x, (m + 36) / 9000, p.z];
    };
    for (let lon = Math.ceil(lon0 / step) * step; lon <= lon1 + 1e-6; lon += step) {
      const pts = [];
      for (let lat = lat0; lat <= lat1 + 1e-6; lat += sub) pts.push(vertex(lon, Math.min(lat, lat1)));
      pushLine(pts);
    }
    for (let lat = Math.ceil(lat0 / step) * step; lat <= lat1 + 1e-6; lat += step) {
      const pts = [];
      for (let lon = lon0; lon <= lon1 + 1e-6; lon += sub) pts.push(vertex(Math.min(lon, lon1), lat));
      pushLine(pts);
    }
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.Float32BufferAttribute(positions, 3));
    assign(lineMeshes, geo);
  }

  function resampleHeights(terrain) {
    const z = builtZ;
    if (z < 0) return;
    const n = 2 ** z;
    const lakeGeo = lakeMeshes[0].geometry;
    const lp = lakeGeo.attributes.position;
    if (lp && lakeSpans.length) {
      for (const span of lakeSpans) {
        const y = (ringHeight(span.ring, terrain) + 16) / 9000;
        for (let i = span.start; i < span.start + span.count; i++) lp.setY(i, y);
      }
      lp.needsUpdate = true;
      lakeGeo.computeVertexNormals();
    }
    const riverGeo = riverMeshes[0].geometry;
    const rp = riverGeo.attributes.position;
    if (rp) {
      for (let i = 0; i < rp.count; i++) {
        const lon = wrapLon(tileXToLon(rp.getX(i), z));
        const lat = latFromMercatorY(rp.getZ(i) / n);
        rp.setY(i, (Math.max(0, terrain.sample(lon, lat)) + 28) / 9000);
      }
      rp.needsUpdate = true;
    }
    const lineGeo = lineMeshes[0].geometry;
    const gp = lineGeo.attributes.position;
    if (gp) {
      for (let i = 0; i < gp.count; i++) {
        const lon = wrapLon(tileXToLon(gp.getX(i), z));
        const my = gp.getZ(i) / n;
        if (my < -0.05 || my > 1.05) continue;
        const lat = latFromMercatorY(Math.min(0.999999, Math.max(0, my)));
        gp.setY(i, (Math.max(0, terrain.sample(lon, lat)) + 36) / 9000);
      }
      gp.needsUpdate = true;
    }
  }

  function ensureSprite(label) {
    if (label.sprite) return label.sprite;
    const style = LABEL_STYLE[label.kind];
    const { tex, aspect } = makeLabelTexture(label.text, style);
    const mat = new THREE.SpriteMaterial({
      map: tex,
      transparent: true,
      depthWrite: false,
      depthTest: false,
      fog: false,
    });
    const sprite = new THREE.Sprite(mat);
    sprite.userData.aspect = aspect;
    sprite.userData.px = style.size + 8;
    sprite.center.set(0.5, 0.5);
    sprite.renderOrder = 16; // above the night and cloud overlays
    labelGroup.add(sprite);
    label.sprite = sprite;
    return sprite;
  }

  function updateLabels(state, terrain) {
    const world = 2 ** state.dataZoom;
    const reach = state.halfReach * 1.15;
    const px = state.orthoSize / state.canvasHeight;
    for (const label of labels) {
      const visible = state.zoom >= label.minZ && state.zoom <= label.maxZ;
      if (!visible) {
        if (label.sprite) label.sprite.visible = false;
        continue;
      }
      let x = lonToTileX(label.lon, state.dataZoom) - state.cx;
      x -= world * Math.round(x / world);
      const z = latToTileY(label.lat, state.dataZoom) - state.cy;
      if (Math.hypot(x, z) > reach) {
        if (label.sprite) label.sprite.visible = false;
        continue;
      }
      const sprite = ensureSprite(label);
      const meters = Math.max(0, terrain.sample(label.lon, label.lat));
      sprite.visible = true;
      sprite.position.set(
        x,
        (meters / 9000) * state.verticalScale + px * 10,
        z,
      );
      const h = label.sprite.userData.px * px;
      sprite.scale.set(h * sprite.userData.aspect, h, 1);
    }
  }

  function addLabel(text, lon, lat, kind, minZ, maxZ) {
    if (!text) return;
    labels.push({ text, lon, lat, kind, minZ, maxZ, sprite: null });
  }

  async function load() {
    const [riverFc, lakeFc, marineFc] = await Promise.all([
      fetch("/data/rivers.geojson").then((r) => r.json()),
      fetch("/data/lakes.geojson").then((r) => r.json()),
      fetch("/data/marine.geojson").then((r) => r.json()),
    ]);
    const byName = new Map();
    for (const f of riverFc.features) {
      if (f.properties.featurecla !== "River") continue;
      const name = f.properties.name_en || f.properties.name;
      const coords = f.geometry.coordinates;
      let weight = 0;
      if (f.geometry.type === "LineString") weight = coords.length;
      else for (const line of coords) weight += line.length;
      const prev = byName.get(name);
      if (!prev || weight > prev.weight) byName.set(name, { feature: f, weight });
    }
    rivers = [...byName.values()].map((v) => v.feature);
    lakes = lakeFc.features;
    for (const f of marineFc.features) {
      const name = f.properties.name_en || f.properties.name;
      if (!name) continue;
      const ring = f.geometry.type === "Polygon"
        ? f.geometry.coordinates[0]
        : f.geometry.coordinates.reduce((a, p) => (p[0].length > a.length ? p[0] : a), []);
      if (!ring?.length) continue;
      const pts = unwrap(ring);
      let sx = 0;
      let sy = 0;
      for (const [lon, lat] of pts) {
        sx += lon;
        sy += lat;
      }
      const kind = (f.properties.scalerank ?? 4) === 0 ? "ocean" : "sea";
      addLabel(
        name,
        wrapLon(sx / pts.length),
        sy / pts.length,
        kind,
        (f.properties.min_label ?? 2) - 0.2,
        (f.properties.max_label ?? 8) + 0.3,
      );
    }
    for (const f of rivers) {
      if ((f.properties.scalerank ?? 9) > 3) continue;
      const name = f.properties.name_en || f.properties.name;
      const lines = f.geometry.coordinates;
      let best = 0;
      let mid = null;
      for (const line of lines) {
        const pts = unwrap(line);
        let len = 0;
        const seg = [];
        for (let i = 1; i < pts.length; i++) {
          const d = Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]);
          seg.push(d);
          len += d;
        }
        if (len <= best) continue;
        best = len;
        let half = len / 2;
        for (let i = 1; i < pts.length; i++) {
          if (seg[i - 1] >= half) {
            const t = seg[i - 1] ? half / seg[i - 1] : 0;
            mid = {
              lon: wrapLon(pts[i - 1][0] + (pts[i][0] - pts[i - 1][0]) * t),
              lat: pts[i - 1][1] + (pts[i][1] - pts[i - 1][1]) * t,
            };
            break;
          }
          half -= seg[i - 1];
        }
      }
      if (!mid) continue;
      const minZ = Math.max(2.4, (f.properties.min_label ?? 4) - 0.8);
      addLabel(name, mid.lon, mid.lat, "river", minZ, 11.6);
    }
    for (const peak of PEAKS) addLabel(peak.name, peak.lon, peak.lat, "peak", 3.3, 11.6);
  }

  let hiddenForCity = false;
  // Natural Earth data is only needed in globe mode: fetch and parse it on first use.
  let ready = null;
  function ensureLoaded() {
    if (!ready) ready = load();
    return ready;
  }

  return {
    ensureLoaded,
    update(state, terrain) {
      if (!state.cityActive) ensureLoaded();
      if (!rivers.length && !lakes.length) return;
      // City mode draws its own water and labels; hide the globe overlays.
      if (state.cityActive) {
        if (!hiddenForCity) {
          for (const g of copies) g.visible = false;
          labelGroup.visible = false;
          hiddenForCity = true;
        }
        return;
      }
      if (hiddenForCity) {
        for (const g of copies) g.visible = true;
        labelGroup.visible = true;
        hiddenForCity = false;
      }
      const n = 2 ** state.dataZoom;
      const px = state.orthoSize / Math.max(1, state.canvasHeight);
      const step = gridStep(state.zoom);
      const gratKey = step <= 2
        ? `${state.dataZoom}|${step}|${Math.round(state.lon / step)}|${Math.round(state.lat / step)}`
        : `${state.dataZoom}|${step}`;
      if (state.dataZoom !== builtZ) {
        buildLakes(n, terrain);
        buildRivers(n, terrain, px);
        buildGraticule(state, terrain);
        builtZ = state.dataZoom;
        builtPx = px;
        builtGrat = gratKey;
        appliedRev = terrain.revision;
      } else if (Math.abs(px - builtPx) / (builtPx || px) > 0.22) {
        buildRivers(n, terrain, px);
        builtPx = px;
      } else if (gratKey !== builtGrat) {
        buildGraticule(state, terrain);
        builtGrat = gratKey;
      } else if (terrain.revision !== appliedRev) {
        clearTimeout(resampleTimer);
        resampleTimer = setTimeout(() => {
          resampleHeights(terrain);
          appliedRev = terrain.revision;
        }, 180);
      }

      root.scale.set(1, state.verticalScale, 1);
      const world = n;
      for (const g of copies) {
        g.position.set(-state.cx + g.userData.wrap * world, 0, -state.cy);
      }
      updateLabels(state, terrain);
    },
  };
}
