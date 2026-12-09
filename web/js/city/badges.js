// Category icon badges: a canvas texture atlas (coloured disc, white ring and
// a simple white glyph per category, drawn here, no assets) rendered as one
// instanced, screen-sized quad mesh. Positions are set by chunks.js each pass.

import * as THREE from "/js/vendor/three.module.js";
import { ALL_CATS, colourOf } from "./poi-categories.js";

const CELL = 64;
const COLS = 8;
const ROWS = 4; // 32 cells >= ALL_CATS.length (24)
export const BADGE_CAP = 150;
const css = (hex) => `#${hex.toString(16).padStart(6, "0")}`;

// Glyphs are drawn inside a ±13 box around (0,0) in white.
const GLYPH = {
  groceries(g) {
    g.beginPath(); g.moveTo(-11, -3); g.lineTo(11, -3); g.lineTo(8, 11); g.lineTo(-8, 11); g.closePath(); g.fill();
    g.beginPath(); g.arc(0, -3, 7, Math.PI, 0); g.stroke();
  },
  cafe(g) {
    g.beginPath(); g.moveTo(-9, -3); g.lineTo(7, -3); g.lineTo(5, 9); g.quadraticCurveTo(-1, 13, -7, 9); g.closePath(); g.fill();
    g.beginPath(); g.arc(8, 2, 4.5, -1.2, 1.4); g.stroke();
    g.beginPath(); g.moveTo(-4, -6); g.quadraticCurveTo(-6, -9, -3, -12); g.moveTo(2, -6); g.quadraticCurveTo(0, -9, 3, -12); g.stroke();
  },
  restaurant(g) {
    g.beginPath(); g.moveTo(-6, -12); g.lineTo(-6, -2); g.moveTo(-10, -12); g.lineTo(-10, -2); g.moveTo(-2, -12); g.lineTo(-2, -2); g.stroke();
    g.beginPath(); g.moveTo(-10, -3); g.quadraticCurveTo(-6, 3, -2, -3); g.stroke();
    g.beginPath(); g.moveTo(-6, 0); g.lineTo(-6, 12); g.stroke();
    g.beginPath(); g.moveTo(7, 12); g.lineTo(7, -12); g.quadraticCurveTo(12, -8, 11, 1); g.lineTo(7, 1); g.stroke();
  },
  bar(g) {
    g.beginPath(); g.moveTo(-11, -11); g.lineTo(11, -11); g.lineTo(0, 1); g.closePath(); g.fill();
    g.beginPath(); g.moveTo(0, 1); g.lineTo(0, 11); g.moveTo(-6, 12); g.lineTo(6, 12); g.stroke();
    g.beginPath(); g.moveTo(5, -15); g.lineTo(1, -8); g.stroke();
  },
  clothing(g) {
    g.beginPath(); g.moveTo(-5, -9); g.lineTo(-12, -4); g.lineTo(-8, 1); g.lineTo(-6, -1); g.lineTo(-6, 11); g.lineTo(6, 11); g.lineTo(6, -1); g.lineTo(8, 1); g.lineTo(12, -4); g.lineTo(5, -9);
    g.quadraticCurveTo(0, -3, -5, -9); g.closePath(); g.fill();
  },
  home(g) {
    g.beginPath(); g.moveTo(-13, -1); g.lineTo(0, -12); g.lineTo(13, -1); g.closePath(); g.fill();
    g.fillRect(-9, -1, 18, 12);
    g.save(); g.globalCompositeOperation = "destination-out"; g.fillRect(-2.5, 4, 5, 7); g.restore();
  },
  pharmacy(g) {
    g.save(); g.rotate(-0.7);
    g.beginPath(); g.roundRect(-13, -6, 26, 12, 6); g.fill();
    g.globalCompositeOperation = "destination-out"; g.fillRect(-1, -7, 2, 14); g.restore();
  },
  vehicles(g) {
    g.beginPath(); g.moveTo(-13, 4); g.lineTo(-11, -2); g.lineTo(-6, -8); g.lineTo(6, -8); g.lineTo(11, -2); g.lineTo(13, 4); g.lineTo(13, 7); g.lineTo(-13, 7); g.closePath(); g.fill();
    g.save(); g.globalCompositeOperation = "destination-out";
    g.beginPath(); g.arc(-7, 8, 4.5, 0, 7); g.arc(7, 8, 4.5, 0, 7); g.fill(); g.restore();
    g.beginPath(); g.arc(-7, 8, 3, 0, 7); g.arc(7, 8, 3, 0, 7); g.fill();
  },
  electronics(g) {
    g.beginPath(); g.roundRect(-7, -13, 14, 26, 3.5); g.fill();
    g.save(); g.globalCompositeOperation = "destination-out"; g.fillRect(-4.5, -9, 9, 15); g.restore();
  },
  leisure(g) {
    g.beginPath();
    for (let i = 0; i < 10; i++) {
      const a = -Math.PI / 2 + (i * Math.PI) / 5;
      const r = i % 2 ? 6 : 14;
      g.lineTo(Math.cos(a) * r, Math.sin(a) * r + 1);
    }
    g.closePath(); g.fill();
  },
  hobby(g) {
    g.beginPath(); g.moveTo(0, -8); g.quadraticCurveTo(-7, -12, -13, -9); g.lineTo(-13, 9); g.quadraticCurveTo(-7, 6, 0, 11); g.closePath(); g.fill();
    g.beginPath(); g.moveTo(1.5, -8); g.quadraticCurveTo(8, -12, 14, -9); g.lineTo(14, 9); g.quadraticCurveTo(8, 6, 1.5, 11); g.closePath(); g.fill();
  },
  personal_care(g) {
    g.beginPath(); g.arc(-6, 8, 4, 0, 7); g.arc(6, 8, 4, 0, 7); g.stroke();
    g.beginPath(); g.moveTo(-4, 5); g.lineTo(8, -12); g.moveTo(4, 5); g.lineTo(-8, -12); g.stroke();
  },
  hotel(g) {
    g.fillRect(-13, 3, 26, 5); g.fillRect(-13, -9, 3.5, 20); g.fillRect(9.5, 3, 3.5, 8);
    g.beginPath(); g.roundRect(-8, -3, 8, 5, 2); g.fill();
    g.beginPath(); g.roundRect(2, -2, 8, 4, 1.5); g.fill();
  },
  school(g) {
    g.beginPath(); g.moveTo(0, -11); g.lineTo(14, -4); g.lineTo(0, 3); g.lineTo(-14, -4); g.closePath(); g.fill();
    g.beginPath(); g.moveTo(-7, 0); g.lineTo(-7, 6); g.quadraticCurveTo(0, 12, 7, 6); g.lineTo(7, 0); g.lineTo(0, 4); g.closePath(); g.fill();
    g.beginPath(); g.moveTo(13, -3); g.lineTo(13, 6); g.stroke();
  },
  hospital(g) { g.fillRect(-4.5, -13, 9, 26); g.fillRect(-13, -4.5, 26, 9); },
  bank(g) {
    g.beginPath(); g.arc(0, 0, 11, 0, 7); g.stroke();
    g.beginPath(); g.moveTo(0, -6); g.lineTo(0, 6); g.moveTo(-4, -3); g.lineTo(4, -3); g.moveTo(-4, 3); g.lineTo(4, 3); g.stroke();
  },
  police(g) {
    g.beginPath(); g.moveTo(0, -13); g.lineTo(11, -9); g.lineTo(10, 2); g.quadraticCurveTo(7, 9, 0, 13); g.quadraticCurveTo(-7, 9, -10, 2); g.lineTo(-11, -9); g.closePath(); g.fill();
    g.save(); g.globalCompositeOperation = "destination-out"; g.beginPath();
    for (let i = 0; i < 10; i++) { const a = -Math.PI / 2 + (i * Math.PI) / 5; const r = i % 2 ? 2.5 : 6; g.lineTo(Math.cos(a) * r, Math.sin(a) * r - 1); }
    g.closePath(); g.fill(); g.restore();
  },
  fire_station(g) {
    g.beginPath(); g.moveTo(1, -14); g.quadraticCurveTo(4, -6, 9, -1); g.quadraticCurveTo(13, 5, 7, 11); g.quadraticCurveTo(0, 15, -7, 11); g.quadraticCurveTo(-12, 5, -6, -2); g.quadraticCurveTo(-4, 1, -2, 1); g.quadraticCurveTo(-3, -7, 1, -14); g.closePath(); g.fill();
  },
  townhall(g) {
    g.beginPath(); g.moveTo(-8, 13); g.lineTo(-8, -13); g.stroke();
    g.beginPath(); g.moveTo(-8, -12); g.lineTo(11, -12); g.lineTo(7, -6); g.lineTo(11, 0); g.lineTo(-8, 0); g.closePath(); g.fill();
  },
  place_of_worship(g) {
    g.beginPath(); g.arc(0, 1, 9, Math.PI, 0); g.lineTo(9, 11); g.lineTo(-9, 11); g.closePath(); g.fill();
    g.beginPath(); g.moveTo(0, -8); g.lineTo(0, -14); g.moveTo(-3, -11); g.lineTo(3, -11); g.stroke();
  },
  library(g) {
    g.fillRect(-12, -10, 6, 21); g.fillRect(-4, -10, 6, 21);
    g.save(); g.rotate(0.28); g.fillRect(5, -10, 6, 21); g.restore();
  },
  museum(g) {
    g.beginPath(); g.moveTo(-13, -4); g.lineTo(0, -13); g.lineTo(13, -4); g.closePath(); g.fill();
    for (const x of [-9, -3, 3, 9]) g.fillRect(x - 1.8, -2, 3.6, 12);
    g.fillRect(-13, 11, 26, 3);
  },
};
GLYPH.university = GLYPH.school;
GLYPH.clinic = GLYPH.hospital;

export function badgeCell(cat) {
  const i = ALL_CATS.indexOf(cat);
  return i < 0 ? 0 : i;
}

export function drawBadgeAtlas(doc = document) {
  const cv = doc.createElement("canvas");
  cv.width = COLS * CELL;
  cv.height = ROWS * CELL;
  const g = cv.getContext("2d");
  ALL_CATS.forEach((cat, i) => {
    const cx = (i % COLS) * CELL + CELL / 2;
    const cy = Math.floor(i / COLS) * CELL + 28;
    g.save();
    g.translate(cx, cy);
    // pin tail + soft shadow
    g.fillStyle = "rgba(20,30,50,0.28)";
    g.beginPath(); g.ellipse(1, 28, 11, 4, 0, 0, 7); g.fill();
    g.fillStyle = "#fff";
    g.beginPath(); g.moveTo(-8, 19); g.lineTo(8, 19); g.lineTo(0, 30); g.closePath(); g.fill();
    g.beginPath(); g.arc(0, 0, 26, 0, 7); g.fill();
    g.fillStyle = css(colourOf(cat));
    g.beginPath(); g.arc(0, 0, 22, 0, 7); g.fill();
    // glyph: draw on a scratch layer so destination-out cut-outs do not erase the disc
    const layer = doc.createElement("canvas");
    layer.width = layer.height = 40;
    const l = layer.getContext("2d");
    l.translate(20, 20);
    l.fillStyle = l.strokeStyle = "#fff";
    l.lineWidth = 3.2;
    l.lineCap = l.lineJoin = "round";
    (GLYPH[cat] || GLYPH.leisure)(l);
    g.drawImage(layer, -20, -20);
    g.restore();
  });
  const tex = new THREE.CanvasTexture(cv);
  tex.generateMipmaps = true;
  tex.minFilter = THREE.LinearMipmapLinearFilter;
  tex.anisotropy = 4;
  return { canvas: cv, texture: tex };
}

const VERT = `
attribute vec3 iPos;
attribute vec4 iUv;
attribute float iOp;
uniform float uPxWorld;
uniform float uSize;
varying vec2 vUv;
varying float vOp;
void main() {
  vUv = iUv.xy + vec2(position.x + 0.5, position.y + 0.5) * iUv.zw;
  vOp = iOp;
  vec4 mv = viewMatrix * vec4(iPos, 1.0);
  float sc = uSize * uPxWorld * (0.55 + 0.45 * iOp);
  mv.xy += (position.xy + vec2(0.0, 0.406)) * sc; // pin tip sits on the anchor
  gl_Position = projectionMatrix * mv;
}`;
const FRAG = `
uniform sampler2D uMap;
varying vec2 vUv;
varying float vOp;
void main() {
  vec4 c = texture2D(uMap, vUv);
  if (c.a * vOp < 0.02) discard;
  gl_FragColor = vec4(c.rgb, c.a * vOp);
}`;

/** Instanced badge layer; add `mesh` to a group. */
export function createBadgeLayer() {
  const atlas = drawBadgeAtlas();
  const geo = new THREE.InstancedBufferGeometry();
  geo.setAttribute("position", new THREE.BufferAttribute(new Float32Array([-0.5, -0.5, 0, 0.5, -0.5, 0, 0.5, 0.5, 0, -0.5, 0.5, 0]), 3));
  geo.setIndex([0, 1, 2, 0, 2, 3]);
  const iPos = new THREE.InstancedBufferAttribute(new Float32Array(BADGE_CAP * 3), 3);
  const iUv = new THREE.InstancedBufferAttribute(new Float32Array(BADGE_CAP * 4), 4);
  const iOp = new THREE.InstancedBufferAttribute(new Float32Array(BADGE_CAP), 1);
  for (const a of [iPos, iUv, iOp]) a.setUsage(THREE.DynamicDrawUsage);
  geo.setAttribute("iPos", iPos);
  geo.setAttribute("iUv", iUv);
  geo.setAttribute("iOp", iOp);
  geo.instanceCount = 0;
  const mat = new THREE.ShaderMaterial({
    uniforms: { uMap: { value: atlas.texture }, uPxWorld: { value: 0.001 }, uSize: { value: 30 } },
    vertexShader: VERT,
    fragmentShader: FRAG,
    transparent: true,
    depthTest: false,
    depthWrite: false,
    fog: false,
    toneMapped: false,
  });
  const mesh = new THREE.Mesh(geo, mat);
  mesh.frustumCulled = false;
  mesh.renderOrder = 19;
  mesh.visible = false;
  mesh.name = "badges";
  const du = 1 / COLS;
  const dv = 1 / ROWS;
  return {
    mesh,
    atlas,
    /** Fill `n` instances: items = [{x, y, z, cat, op}] (world coords). */
    set(items, n, pxWorld, sizePx) {
      mat.uniforms.uPxWorld.value = pxWorld;
      mat.uniforms.uSize.value = sizePx;
      for (let i = 0; i < n; i++) {
        const b = items[i];
        iPos.setXYZ(i, b.x, b.y, b.z);
        const c = badgeCell(b.cat);
        iUv.setXYZW(i, (c % COLS) * du, 1 - (Math.floor(c / COLS) + 1) * dv, du, dv);
        iOp.setX(i, b.op);
      }
      iPos.needsUpdate = iUv.needsUpdate = iOp.needsUpdate = true;
      geo.instanceCount = n;
      mesh.visible = n > 0;
    },
    hide() { geo.instanceCount = 0; mesh.visible = false; },
  };
}
