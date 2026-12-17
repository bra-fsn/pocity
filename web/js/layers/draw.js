// THREE helpers shared by the map layers. Materials marked shared are not
// disposed with a chunk. Textures need a DOM; without one the meshes stay
// untextured so headless checks can still build geometry.

import * as THREE from "/js/vendor/three.module.js";
import { createLru } from "./lru.js";

const mats = new Map();

export function basicMat(color, opacity) {
  const key = color + "/" + opacity;
  let m = mats.get(key);
  if (m) return m;
  m = new THREE.MeshBasicMaterial({
    color,
    transparent: opacity < 1,
    opacity,
    depthWrite: opacity >= 1,
    side: THREE.DoubleSide,
    polygonOffset: true,
    polygonOffsetFactor: -1,
    polygonOffsetUnits: -1,
  });
  m.userData.shared = true;
  mats.set(key, m);
  return m;
}

export function disposeTree(obj) {
  if (!obj) return;
  obj.traverse((node) => {
    if (node.isInstancedMesh && typeof node.dispose === "function") node.dispose();
    if (node.geometry && !node.geometry.userData?.shared) node.geometry.dispose();
    const mat = node.material;
    if (!mat || mat.userData?.shared) return;
    const list = Array.isArray(mat) ? mat : [mat];
    for (const m of list) {
      if (m.map && !m.map.userData?.shared) m.map.dispose();
      m.dispose();
    }
  });
  obj.removeFromParent();
}

export function ribbonGeometry(pts, halfW, yLift) {
  const n = pts.length;
  const positions = new Float32Array(n * 18);
  let o = 0;
  for (let i = 0; i < n; i++) {
    const a = pts[i];
    const b = pts[(i + 1) % n];
    let dx = b.x - a.x;
    let dz = b.z - a.z;
    const len = Math.hypot(dx, dz) || 1;
    dx /= len;
    dz /= len;
    const px = -dz * halfW;
    const pz = dx * halfW;
    const y0 = (a.y || 0) + yLift;
    const y1 = (b.y || 0) + yLift;
    const tri = [
      a.x + px, y0, a.z + pz, a.x - px, y0, a.z - pz, b.x - px, y1, b.z - pz,
      a.x + px, y0, a.z + pz, b.x - px, y1, b.z - pz, b.x + px, y1, b.z + pz,
    ];
    for (let k = 0; k < 18; k++) positions[o++] = tri[k];
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.BufferAttribute(positions, 3));
  return g;
}

export function addRibbon(parent, pts, halfW, color, opacity, yLift) {
  if (!pts || pts.length < 3) return null;
  const mesh = new THREE.Mesh(ribbonGeometry(pts, halfW, yLift), basicMat(color, opacity));
  mesh.frustumCulled = false;
  mesh.renderOrder = 3;
  parent.add(mesh);
  return mesh;
}

export function prismGroup(pts, topLift, wallMat, roofMat) {
  const group = new THREE.Group();
  const n = pts.length;
  if (n < 3) return group;
  const wallPos = new Float32Array(n * 18);
  let o = 0;
  for (let i = 0; i < n; i++) {
    const a = pts[i];
    const b = pts[(i + 1) % n];
    const y0 = a.y || 0;
    const y1 = b.y || 0;
    const aT = y0 + topLift;
    const bT = y1 + topLift;
    const tri = [
      a.x, y0, a.z, b.x, y0, b.z, b.x, bT, b.z,
      a.x, y0, a.z, b.x, bT, b.z, a.x, aT, a.z,
    ];
    for (let k = 0; k < 18; k++) wallPos[o++] = tri[k];
  }
  const walls = new THREE.Mesh(new THREE.BufferGeometry(), wallMat);
  walls.geometry.setAttribute("position", new THREE.BufferAttribute(wallPos, 3));
  walls.frustumCulled = false;
  walls.renderOrder = 2;
  group.add(walls);
  try {
    const shape = new THREE.Shape();
    shape.moveTo(pts[0].x, pts[0].z);
    for (let i = 1; i < n; i++) shape.lineTo(pts[i].x, pts[i].z);
    shape.closePath();
    const roofG = new THREE.ShapeGeometry(shape);
    const pos = roofG.attributes.position;
    let cy = 0;
    for (let i = 0; i < pts.length; i++) cy += pts[i].y || 0;
    cy = cy / pts.length + topLift;
    for (let i = 0; i < pos.count; i++) pos.setXYZ(i, pos.getX(i), cy, pos.getY(i));
    pos.needsUpdate = true;
    const roof = new THREE.Mesh(roofG, roofMat);
    roof.frustumCulled = false;
    roof.renderOrder = 2;
    group.add(roof);
  } catch { /* a broken ring still keeps its walls */ }
  return group;
}

export function hasCanvas() {
  return typeof document !== "undefined" && typeof document.createElement === "function";
}

// Bounded: keys include display names, prices and the language. A disposed
// texture that is still on screen simply re-uploads from its canvas.
const texCache = createLru(400, (tex) => tex.dispose());

export function canvasTexture(key, draw, w, h) {
  if (!hasCanvas()) return null;
  const hit = texCache.get(key);
  if (hit) return hit;
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const g = c.getContext("2d");
  if (!g) return null;
  draw(g, w, h);
  const tex = new THREE.CanvasTexture(c);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.needsUpdate = true;
  tex.userData.shared = true;
  texCache.set(key, tex);
  return tex;
}

export function plankMaterial() {
  const tex = canvasTexture("plank", (g, w, h) => {
    g.fillStyle = "#6a533c";
    g.fillRect(0, 0, w, h);
    g.strokeStyle = "#3a2c1e";
    g.lineWidth = 2;
    for (let y = 6; y < h; y += 10) {
      g.beginPath();
      g.moveTo(0, y);
      g.lineTo(w, y + 1);
      g.stroke();
    }
    g.strokeStyle = "#2a2118";
    g.strokeRect(1, 1, w - 2, h - 2);
  }, 64, 64);
  const mat = basicMat(0x5c564c, 0.9);
  if (tex && !mat.map) {
    mat.map = tex;
    mat.color.setHex(0xffffff);
    mat.needsUpdate = true;
  }
  return mat;
}

let plankReady = false;
export function brokenMaterials() {
  if (!plankReady) {
    plankReady = true;
    plankMaterial();
  }
  return {
    wall: plankMaterial(),
    roof: basicMat(0x3a3834, 0.92),
  };
}

export function makeSprite(texture, wM, hM, k) {
  const mat = new THREE.SpriteMaterial({
    map: texture || null,
    transparent: true,
    depthWrite: false,
    depthTest: false,
    sizeAttenuation: true,
  });
  const s = new THREE.Sprite(mat);
  const kk = k > 1e-6 ? k : 1;
  s.scale.set(wM / kk, hM, 1);
  s.frustumCulled = false;
  s.renderOrder = 6;
  return s;
}

export function fitSprite(sprite, wM, hM, k) {
  const kk = k > 1e-6 ? k : 1;
  sprite.scale.set(wM / kk, hM, 1);
}

export function labelTexture(cacheKey, lines, opts = {}) {
  const w = opts.w || 256;
  const h = opts.h || 128;
  return canvasTexture(cacheKey, (g) => {
    g.clearRect(0, 0, w, h);
    roundRect(g, 4, 4, w - 8, h - 8, 28, opts.bg || "rgba(255,255,255,0.94)", opts.stroke || "#26323d");
    g.fillStyle = opts.color || "#26323d";
    g.textAlign = "center";
    g.textBaseline = "middle";
    const n = lines.length;
    lines.forEach((line, i) => {
      g.font = line.font || "700 36px Fredoka, sans-serif";
      g.fillStyle = line.color || opts.color || "#26323d";
      const y = h / 2 + (i - (n - 1) / 2) * (line.size || 40);
      g.fillText(line.text, w / 2, y);
    });
  }, w, h);
}

function roundRect(g, x, y, w, h, r, fill, stroke) {
  g.beginPath();
  g.moveTo(x + r, y);
  g.arcTo(x + w, y, x + w, y + h, r);
  g.arcTo(x + w, y + h, x, y + h, r);
  g.arcTo(x, y + h, x, y, r);
  g.arcTo(x, y, x + w, y, r);
  g.closePath();
  g.fillStyle = fill;
  g.fill();
  if (stroke) {
    g.strokeStyle = stroke;
    g.lineWidth = 6;
    g.stroke();
  }
}

export function gavelTexture() {
  return canvasTexture("gavel", (g, w, h) => {
    g.clearRect(0, 0, w, h);
    g.fillStyle = "rgba(255,255,255,0.94)";
    g.beginPath();
    g.arc(w / 2, h / 2, w * 0.46, 0, Math.PI * 2);
    g.fill();
    g.strokeStyle = "#c88a0c";
    g.lineWidth = 8;
    g.stroke();
    g.strokeStyle = "#6b4a16";
    g.lineWidth = 10;
    g.lineCap = "round";
    g.beginPath();
    g.moveTo(w * 0.32, h * 0.62);
    g.lineTo(w * 0.62, h * 0.34);
    g.stroke();
    g.strokeStyle = "#8d5a1d";
    g.lineWidth = 16;
    g.beginPath();
    g.moveTo(w * 0.55, h * 0.28);
    g.lineTo(w * 0.78, h * 0.42);
    g.stroke();
  }, 128, 128);
}

export function moodTexture(mood) {
  return canvasTexture("mood:" + mood, (g, w, h) => {
    g.clearRect(0, 0, w, h);
    g.fillStyle = "rgba(255,255,255,0.95)";
    g.beginPath();
    g.arc(w / 2, h / 2 + 4, w * 0.38, 0, Math.PI * 2);
    g.fill();
    g.strokeStyle = "#26323d";
    g.lineWidth = 4;
    g.stroke();
    g.fillStyle = "#26323d";
    const cx = w / 2;
    const cy = h / 2 + 2;
    if (mood === "tired") {
      g.strokeStyle = "#26323d";
      g.beginPath();
      g.moveTo(cx - 18, cy - 6);
      g.lineTo(cx - 6, cy - 6);
      g.moveTo(cx + 6, cy - 6);
      g.lineTo(cx + 18, cy - 6);
      g.stroke();
    } else {
      g.beginPath();
      g.arc(cx - 12, cy - 4, 3, 0, Math.PI * 2);
      g.arc(cx + 12, cy - 4, 3, 0, Math.PI * 2);
      g.fill();
    }
    g.strokeStyle = "#a33b4a";
    g.lineWidth = 3;
    g.beginPath();
    if (mood === "happy") g.arc(cx, cy + 4, 10, 0.2, Math.PI - 0.2);
    else if (mood === "grumpy") g.arc(cx, cy + 16, 10, Math.PI + 0.3, -0.3);
    else if (mood === "hungry") g.ellipse(cx, cy + 10, 6, 5, 0, 0, Math.PI * 2);
    else if (mood === "bored" || mood === "tired") {
      g.moveTo(cx - 8, cy + 10);
      g.lineTo(cx + 8, cy + 10);
    } else g.arc(cx, cy + 6, 8, 0.3, Math.PI - 0.3);
    g.stroke();
    if (mood === "hungry") g.fill();
  }, 96, 96);
}

export function zzzTexture(letter) {
  return canvasTexture("zzz:" + letter, (g, w, h) => {
    g.clearRect(0, 0, w, h);
    g.fillStyle = "rgba(255,255,255,0.94)";
    roundRect(g, 2, 8, w - 4, h - 16, 16, "rgba(255,255,255,0.94)", "#26323d");
    g.fillStyle = "#3a4a7a";
    g.font = "700 42px Fredoka, sans-serif";
    g.textAlign = "center";
    g.textBaseline = "middle";
    g.fillText(letter, w / 2, h / 2);
  }, 96, 64);
}

export function ringTexture(frac) {
  const q = Math.round(Math.max(0, Math.min(1, frac)) * 24);
  return canvasTexture("ring:" + q, (g, w, h) => {
    g.clearRect(0, 0, w, h);
    g.strokeStyle = "rgba(38,50,61,0.25)";
    g.lineWidth = 8;
    g.beginPath();
    g.arc(w / 2, h / 2, w * 0.42, 0, Math.PI * 2);
    g.stroke();
    g.strokeStyle = "#e07a3d";
    g.lineWidth = 8;
    g.lineCap = "round";
    g.beginPath();
    g.arc(w / 2, h / 2, w * 0.42, -Math.PI / 2, -Math.PI / 2 + Math.PI * 2 * (q / 24));
    g.stroke();
  }, 128, 128);
}

export function weedGeometry() {
  const g = new THREE.ConeGeometry(0.35, 1.15, 5);
  g.translate(0, 0.55, 0);
  return g;
}

export function capsuleGeometry() {
  const g = new THREE.CapsuleGeometry(0.28, 0.9, 2, 6);
  g.translate(0, 0.75, 0);
  return g;
}

export function carGeometry() {
  const g = new THREE.BoxGeometry(1.8, 1.1, 4.2);
  g.translate(0, 0.55, 0);
  return g;
}

export function umbrellaGeometry() {
  const g = new THREE.ConeGeometry(0.7, 0.28, 7);
  g.translate(0, 2.0, 0);
  return g;
}

/** A shared-attribute BufferGeometry from a shapes.js result (position, normal, aPart, aSwing). */
export function shapeGeometry(shape) {
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.BufferAttribute(shape.position, 3));
  g.setAttribute("normal", new THREE.BufferAttribute(shape.normal, 3));
  g.setAttribute("aPart", new THREE.BufferAttribute(shape.part, 1));
  g.setAttribute("aSwing", new THREE.BufferAttribute(shape.swing, 2));
  return g;
}

/**
 * One car of a passenger multiple unit, in metres: z is the travel direction, y up from the rail.
 * `cab` adds a rounded, tapered driving end at +z (the nose is lower and narrower than the body);
 * the plain car is a long low box for the middle of the set.
 */
export function trainCarGeometry(cab, len = 21) {
  const hl = len / 2;
  const hw = 1.45;
  const top = 3.6;
  const rings = cab
    ? [
      { z: -hl, hw, y0: 0.35, y1: top },
      { z: hl - 3.4, hw, y0: 0.35, y1: top },
      { z: hl - 1.6, hw: hw * 0.9, y0: 0.4, y1: top - 0.25 },
      { z: hl - 0.5, hw: hw * 0.72, y0: 0.55, y1: top - 0.8 },
      { z: hl, hw: hw * 0.5, y0: 0.7, y1: top - 1.25 },
    ]
    : [{ z: -hl, hw, y0: 0.35, y1: top }, { z: hl, hw, y0: 0.35, y1: top }];
  const pos = [];
  const quad = (a, b, c, d) => pos.push(...a, ...b, ...c, ...a, ...c, ...d);
  const corner = (r, sx, top2) => [sx * r.hw, top2 ? r.y1 : r.y0, r.z];
  for (let i = 0; i + 1 < rings.length; i++) {
    const r0 = rings[i];
    const r1 = rings[i + 1];
    quad(corner(r0, 1, true), corner(r1, 1, true), corner(r1, -1, true), corner(r0, -1, true)); // roof
    quad(corner(r0, -1, false), corner(r1, -1, false), corner(r1, 1, false), corner(r0, 1, false)); // floor
    quad(corner(r0, 1, false), corner(r1, 1, false), corner(r1, 1, true), corner(r0, 1, true)); // right side
    quad(corner(r0, -1, true), corner(r1, -1, true), corner(r1, -1, false), corner(r0, -1, false)); // left side
  }
  const end = (r, sign) => {
    const a = corner(r, 1, false);
    const b = corner(r, -1, false);
    const c = corner(r, -1, true);
    const d = corner(r, 1, true);
    if (sign > 0) quad(a, d, c, b);
    else quad(a, b, c, d);
  };
  end(rings[0], -1);
  end(rings[rings.length - 1], 1);
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
  return g;
}
