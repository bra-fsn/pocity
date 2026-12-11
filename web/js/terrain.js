import * as THREE from "/js/vendor/three.module.js";
import {
  dataZoomFor,
  decodeTerrarium,
  latFromMercatorY,
  latToTileY,
  lonToTileX,
} from "./coords.js";
import { writeVertexColor } from "./palette.js";
import { getTerrainTile } from "./city/source.js";

const SEG = 72;
const STRIDE = SEG + 1;
const BASE_Z = 2;
const MAX_CONCURRENCY = 6;

function bilinear(grid, fx, fy) {
  const x = Math.min(SEG - 1e-4, Math.max(0, fx * SEG));
  const y = Math.min(SEG - 1e-4, Math.max(0, fy * SEG));
  const x0 = Math.floor(x);
  const y0 = Math.floor(y);
  const tx = x - x0;
  const ty = y - y0;
  const at = (yy, xx) => grid[yy * STRIDE + xx];
  const a = at(y0, x0) * (1 - tx) + at(y0, x0 + 1) * tx;
  const b = at(y0 + 1, x0) * (1 - tx) + at(y0 + 1, x0 + 1) * tx;
  return a * (1 - ty) + b * ty;
}

function buildGeometry(elev, z, tx, ty) {
  const geo = new THREE.PlaneGeometry(1, 1, SEG, SEG);
  geo.rotateX(-Math.PI / 2);
  const pos = geo.attributes.position;
  const colors = new Float32Array(pos.count * 3);
  const n = 2 ** z;
  let water = 0;
  for (let j = 0; j <= SEG; j++) {
    for (let i = 0; i <= SEG; i++) {
      const idx = j * STRIDE + i;
      const meters = elev[idx];
      if (meters <= 0) water++;
      pos.setY(idx, meters / 9000);
      const lat = latFromMercatorY((ty + j / SEG) / n);
      writeVertexColor(colors, idx * 3, meters, lat);
    }
  }
  pos.needsUpdate = true;
  geo.setAttribute("color", new THREE.BufferAttribute(colors, 3));
  geo.computeVertexNormals();
  return { geo, waterRatio: water / (STRIDE * STRIDE) };
}

async function fetchElev(z, x, y) {
  const bytes = await getTerrainTile(z, x, y);
  const bitmap = await createImageBitmap(new Blob([bytes]));
  const canvas = document.createElement("canvas");
  canvas.width = bitmap.width;
  canvas.height = bitmap.height;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  ctx.drawImage(bitmap, 0, 0);
  bitmap.close();
  const img = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
  const elev = new Float32Array(STRIDE * STRIDE);
  const w = canvas.width;
  const h = canvas.height;
  for (let j = 0; j <= SEG; j++) {
    const py = Math.min(h - 1, Math.round((j / SEG) * (h - 1)));
    for (let i = 0; i <= SEG; i++) {
      const px = Math.min(w - 1, Math.round((i / SEG) * (w - 1)));
      const o = (py * w + px) * 4;
      elev[j * STRIDE + i] = decodeTerrarium(img[o], img[o + 1], img[o + 2]);
    }
  }
  return elev;
}

export function createTerrain(scene) {
  const landMat = new THREE.MeshLambertMaterial({ vertexColors: true });
  const baseMat = landMat.clone();
  baseMat.polygonOffset = true;
  baseMat.polygonOffsetFactor = 1;
  baseMat.polygonOffsetUnits = 1;

  const waterDay = new THREE.Color(0x1b7598);
  const waterNight = new THREE.Color(0x0f3248);
  const waterMat = new THREE.MeshPhongMaterial({
    color: 0x1b7598,
    specular: 0xb7e2ef,
    shininess: 24,
    transparent: true,
    opacity: 0.4,
    depthWrite: false,
    polygonOffset: true,
    polygonOffsetFactor: -2,
    polygonOffsetUnits: -2,
  });

  const tiles = new Map();
  const inflight = new Map();
  const attempts = new Map();
  const failed = new Set();
  let revision = 0;
  let queue = [];
  let active = 0;

  function pump() {
    while (active < MAX_CONCURRENCY && queue.length) {
      const job = queue.shift();
      if (tiles.has(job.key) || inflight.has(job.key)) continue;
      active++;
      const p = fetchElev(job.z, job.x, job.y)
        .then((elev) => {
          if (inflight.get(job.key) !== p) return;
          const rec = makeRecord(job.z, job.x, job.y, elev);
          tiles.set(job.key, rec);
          revision++;
        })
        .catch((err) => {
          const nTry = (attempts.get(job.key) || 0) + 1;
          attempts.set(job.key, nTry);
          if (nTry < 3) queue.push(job);
          else {
            failed.add(job.key);
            console.warn(err);
          }
        })
        .finally(() => {
          inflight.delete(job.key);
          active--;
          pump();
        });
      inflight.set(job.key, p);
    }
  }

  function makeRecord(z, x, y, elev) {
    const { geo, waterRatio } = buildGeometry(elev, z, x, y);
    const land = new THREE.Mesh(geo, z === BASE_Z ? baseMat : landMat);
    land.renderOrder = z === BASE_Z ? 0 : 1;
    const group = new THREE.Group();
    group.add(land);
    let water = null;
    // Sea level sheet. Hidden on the coarse underlay while a finer zoom is active,
    // otherwise the two transparent layers stack and darken the oceans.
    if (waterRatio > 0) {
      const wgeo = new THREE.PlaneGeometry(1, 1, 1, 1);
      wgeo.rotateX(-Math.PI / 2);
      const wp = wgeo.attributes.position;
      for (let i = 0; i < wp.count; i++) wp.setY(i, 2 / 9000);
      water = new THREE.Mesh(wgeo, waterMat);
      water.renderOrder = 2;
      group.add(water);
    }
    scene.add(group);
    return { z, x, y, elev, geo, land, water, group, clones: [] };
  }

  function ensureClone(rec) {
    const g = new THREE.Group();
    const land = new THREE.Mesh(rec.geo, rec.land.material);
    land.renderOrder = rec.land.renderOrder;
    g.add(land);
    if (rec.water) {
      const water = new THREE.Mesh(rec.water.geometry, waterMat);
      water.renderOrder = 2;
      g.add(water);
    }
    scene.add(g);
    rec.clones.push(g);
    return g;
  }

  function drop(key) {
    const rec = tiles.get(key);
    if (!rec) return;
    disposeRecord(rec);
    tiles.delete(key);
  }

  function disposeRecord(rec) {
    scene.remove(rec.group);
    for (const c of rec.clones) scene.remove(c);
    rec.geo.dispose();
    if (rec.water) rec.water.geometry.dispose();
  }

  function spotsFor(rec, cx, cy, dataZoom, limit) {
    const S = 2 ** (dataZoom - rec.z);
    const world = 2 ** dataZoom;
    const half = S / 2;
    const baseDx = (rec.x + 0.5) * S - cx;
    const wrapped = baseDx - world * Math.round(baseDx / world);
    const zz = (rec.y + 0.5) * S - cy;
    const out = [];
    for (const dx of [wrapped - world, wrapped, wrapped + world]) {
      // Distance from the view center to the tile square, so a coarse tile
      // that covers the camera still counts when its center is far away.
      const ax = Math.max(0, Math.abs(dx) - half);
      const az = Math.max(0, Math.abs(zz) - half);
      if (Math.hypot(ax, az) <= limit) out.push({ x: dx, z: zz, s: S });
    }
    return out;
  }

  function place(rec, spots, verticalScale, dataZoom, dropY) {
    const groups = [rec.group, ...rec.clones];
    while (groups.length < spots.length) groups.push(ensureClone(rec));
    const showWater = rec.water && rec.z === dataZoom;
    for (let i = 0; i < groups.length; i++) {
      const g = groups[i];
      if (i < spots.length) {
        // City mode: the coarse world underlay is hidden and fine tiles sink
        // below the city ground, which is the visible surface.
        g.visible = !(dropY > 0 && rec.z === BASE_Z && dataZoom !== BASE_Z);
        g.position.set(spots[i].x, -dropY, spots[i].z);
        g.scale.set(spots[i].s, verticalScale, spots[i].s);
        const sheet = g.children[1];
        if (sheet) sheet.visible = showWater;
      } else {
        g.visible = false;
      }
    }
  }

  function neededKeys(view) {
    const dataZoom = dataZoomFor(view.zoom);
    const n = 2 ** dataZoom;
    const cx = lonToTileX(view.lon, dataZoom);
    const cy = latToTileY(view.lat, dataZoom);
    const half = view.halfReach;
    const r = Math.min(8, Math.ceil(half));
    const keys = new Set();
    const want = [];
    const x0 = Math.floor(cx);
    const y0 = Math.floor(cy);
    for (let dy = -r; dy <= r; dy++) {
      const ty = y0 + dy;
      if (ty < 0 || ty >= n) continue;
      for (let dx = -r; dx <= r; dx++) {
        const tx = ((x0 + dx) % n + n) % n;
        const key = `${dataZoom}/${tx}/${ty}`;
        if (keys.has(key)) continue;
        keys.add(key);
        let ddx = tx + 0.5 - cx;
        ddx -= n * Math.round(ddx / n);
        const dist = Math.hypot(ddx, ty + 0.5 - cy);
        if (dist <= half + 0.8) want.push({ key, z: dataZoom, x: tx, y: ty, dist });
      }
    }
    if (dataZoom !== BASE_Z) {
      const bn = 2 ** BASE_Z;
      for (let y = 0; y < bn; y++) {
        for (let x = 0; x < bn; x++) {
          const key = `${BASE_Z}/${x}/${y}`;
          keys.add(key);
          want.push({ key, z: BASE_Z, x, y, dist: 100 + Math.hypot(x - 1.5, y - 1.5) });
        }
      }
    }
    return { keys, want, dataZoom, cx, cy };
  }

  function sample(lon, lat) {
    const dataZoom = dataZoomFor(sample.zoom ?? MIN_SAFE);
    for (let z = dataZoom; z >= BASE_Z; z--) {
      const n = 2 ** z;
      let tx = Math.floor(lonToTileX(lon, z));
      tx = ((tx % n) + n) % n;
      const fy = latToTileY(lat, z);
      const ty = Math.floor(fy);
      if (ty < 0 || ty >= n) continue;
      const rec = tiles.get(`${z}/${tx}/${ty}`);
      if (!rec) continue;
      const fx = Math.min(0.999999, Math.max(0, lonToTileX(lon, z) - tx));
      const fyLocal = Math.min(0.999999, Math.max(0, fy - ty));
      return bilinear(rec.elev, fx, fyLocal);
    }
    return 0;
  }
  const MIN_SAFE = 2;
  sample.zoom = MIN_SAFE;

  return {
    get revision() {
      return revision;
    },
    get loading() {
      return inflight.size + queue.length;
    },
    sample,
    // 0 = day, 1 = full night. Darkens the globe's sea sheet.
    setNight(amount) {
      const t = Math.min(1, Math.max(0, amount || 0));
      waterMat.color.copy(waterDay).lerp(waterNight, t);
      waterMat.opacity = 0.4 - 0.12 * t;
    },
    update(view) {
      const { keys, want, dataZoom, cx, cy } = neededKeys(view);
      sample.zoom = dataZoom;
      for (const key of tiles.keys()) {
        if (!keys.has(key)) drop(key);
      }
      const queued = new Set(queue.map((j) => j.key));
      const fresh = want
        .filter((j) => !tiles.has(j.key) && !inflight.has(j.key) && !queued.has(j.key) && !failed.has(j.key))
        .sort((a, b) => a.dist - b.dist);
      queue = queue.filter((j) => keys.has(j.key));
      queue.push(...fresh);
      pump();

      const limit = view.halfReach + 1.4;
      for (const rec of tiles.values()) {
        if (rec.z !== dataZoom && rec.z !== BASE_Z) continue;
        const spots = spotsFor(rec, cx, cy, dataZoom, limit);
        place(rec, spots, view.verticalScale, dataZoom, ((view.terrainDrop || 0) / 9000) * view.verticalScale);
      }
    },
  };
}
