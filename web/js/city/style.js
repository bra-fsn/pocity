// Palette, shared materials and instanced tree geometry for city mode.

import * as THREE from "/js/vendor/three.module.js";
import { WX, patchWeather } from "../weather/uniforms.js";
import { CLASS_COUNT, PROPENSITY } from "./occupancy.js";

export const PALETTE = {
  skyTop: 0x8eb7dc,
  haze: 0xd7e6f0,
  water: { deep: 0x3fa9f5, shallow: 0xa4e8ff, foam: 0xffffff },
  sun: 0xfff1dc,
  hemiSky: 0xcfe6ff,
  hemiGround: 0xb9a98c,
};

// Plot highlight colours by game state.
export const PLOT_STATE = {
  bid: { fill: 0xffd23a, edge: 0xffb300, alpha: 0.42 },
  owned: { fill: 0x3d8bff, edge: 0x1d5fd6, alpha: 0.42 },
  rival: { fill: 0xff5a4d, edge: 0xd12a1e, alpha: 0.42 },
  selected: { fill: 0xffffff, edge: 0xff8a1f, alpha: 0.3 },
};

// City meshes carry no normal attribute (flat shading uses screen-space
// derivatives). The shadow code normalises the missing normal into NaN, so
// the normal-offset term is replaced by zero.
function patchShadowNormal(shader) {
  shader.vertexShader = shader.vertexShader.replace(
    "#include <shadowmap_vertex>",
    THREE.ShaderChunk.shadowmap_vertex.replace("inverseTransformDirection( transformedNormal, viewMatrix )", "vec3( 0.0 )"),
  );
}


// Dissolve ("screen door") fade: every opaque city material can be faded per
// mesh without blending or sorting. The mesh sets `material.userData.fade.value`
// in onBeforeRender (see chunks.js) before each draw.
const FADE_DECL = `
uniform float uFade;
float fadeNoise(vec2 p) { return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715)))); }`;
const FADE_TEST = "if (uFade < 0.999 && fadeNoise(gl_FragCoord.xy) >= uFade) discard;";

function addFade(material) {
  const prior = material.onBeforeCompile;
  const fade = { value: 1 };
  material.userData.fade = fade;
  material.onBeforeCompile = (shader, renderer) => {
    if (prior) prior.call(material, shader, renderer);
    shader.uniforms.uFade = fade;
    shader.fragmentShader = shader.fragmentShader
      .replace("#include <common>", `#include <common>\n${FADE_DECL}`)
      .replace("void main() {", `void main() {\n${FADE_TEST}`);
  };
  return material;
}

export function createMaterials() {
  // wx = per-material weather weights (see weather/uniforms.js); each distinct
  // weighting needs its own program key.
  const lambert = (extra = {}, wx = null, key = "city-lambert") => {
    const m = new THREE.MeshLambertMaterial({ vertexColors: true, flatShading: true, ...extra });
    m.onBeforeCompile = (shader) => {
      patchShadowNormal(shader);
      if (wx) patchWeather(shader, wx);
    };
    m.customProgramCacheKey = () => key;
    return m;
  };

  const ground = lambert({}, { wet: 0.25, snow: 1 }, "city-ground");
  const sidewalks = lambert({ polygonOffset: true, polygonOffsetFactor: -1, polygonOffsetUnits: -1 }, { wet: 0.7, snow: 1 }, "city-sidewalks");
  const roads = lambert({ polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -2 }, { wet: 1, snow: 0.55 }, "city-roads");
  const markings = lambert({ polygonOffset: true, polygonOffsetFactor: -3, polygonOffsetUnits: -3 }, { wet: 0.7, snow: 0.2 }, "city-markings");

  const buildings = lambert();
  buildings.shadowSide = THREE.DoubleSide;
  // uNight is 0 in daylight and 1 after dark (smooth over ±6° of sun elevation).
  // aLit packs the building class (integer part) and its stable propensity
  // (fraction). uOcc[class] is occupancy x darkness for that class (occupancy.js,
  // set by chunks.js about once per game minute). A window is lit when its hash
  // is below uOcc[class] x propensity.
  const uNight = { value: 0 };
  const uOcc = { value: new Array(CLASS_COUNT).fill(0) };
  buildings.userData.uNight = uNight;
  buildings.userData.uOcc = uOcc;
  buildings.onBeforeCompile = (shader) => {
    patchShadowNormal(shader);
    patchWeather(shader, { wet: 0.1, snow: 1 });
    shader.uniforms.uNight = uNight;
    shader.uniforms.uOcc = uOcc;
    shader.vertexShader = shader.vertexShader
      .replace("#include <common>", "#include <common>\nvarying vec2 vWin;\nvarying float vLit;\nattribute float aLit;")
      .replace("#include <begin_vertex>", "#include <begin_vertex>\nvWin = uv;\nvLit = aLit;");
    shader.fragmentShader = shader.fragmentShader
      .replace(
        "#include <common>",
        `#include <common>
varying vec2 vWin;
varying float vLit;
uniform float uNight;
uniform float uOcc[${CLASS_COUNT}];
float nightGlow;
float winHash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float winBox(float a, float b, float x, float aa) {
  return smoothstep(a - aa, a + aa, x) * (1.0 - smoothstep(b - aa, b + aa, x));
}`,
      )
      .replace(
        "#include <color_fragment>",
        `#include <color_fragment>
nightGlow = 0.0;
if (vWin.y > -100.0) {
  float glass = step(vColor.r + 0.015, vColor.b);
  vec2 cell = vec2(vWin.x / mix(3.3, 2.5, glass), (vWin.y - 1.0) / mix(3.2, 3.6, glass));
  vec2 id = floor(cell);
  vec2 f = fract(cell);
  float aa = max(0.02, max(fwidth(cell.x), fwidth(cell.y)) * 0.75);
  float fade = 1.0 - smoothstep(0.3, 0.7, max(fwidth(cell.x), fwidth(cell.y)));
  float lo = mix(0.27, 0.12, glass);
  float vo = mix(0.3, 0.22, glass);
  float box = winBox(lo, 1.0 - lo, f.x, aa) * winBox(vo, 0.84, f.y, aa);
  box *= step(0.0, vWin.y - 1.0) * fade;
  float h = winHash(id + floor(vWin.x * 0.0));
  vec3 glassCol = mix(vec3(0.07, 0.17, 0.32), vec3(0.2, 0.4, 0.6), h);
  glassCol = mix(glassCol, vec3(0.55, 0.62, 0.66), step(0.93, h) * 0.8);
  diffuseColor.rgb = mix(diffuseColor.rgb, glassCol, box * 0.8);
  float litCls = floor(vLit);
  float prop = mix(${PROPENSITY.min.toFixed(3)}, ${PROPENSITY.max.toFixed(3)}, vLit - litCls);
  float lit = step(winHash(id + 19.0), clamp(uOcc[int(litCls)] * prop, 0.0, 1.0));
  diffuseColor.rgb = mix(diffuseColor.rgb, diffuseColor.rgb * vec3(0.45, 0.52, 0.64), uNight * box * (1.0 - lit));
  nightGlow = box * lit * uNight * (0.9 + 0.55 * glass);
}`,
      )
      .replace("#include <opaque_fragment>", "outgoingLight += vec3(1.0, 0.68, 0.32) * nightGlow;\n#include <opaque_fragment>");
  };
  buildings.customProgramCacheKey = () => "city-buildings-night";

  const water = new THREE.ShaderMaterial({
    uniforms: THREE.UniformsUtils.merge([
      THREE.UniformsLib.fog,
      {
        uTime: { value: 0 },
        uDeep: { value: new THREE.Color(PALETTE.water.deep) },
        uShallow: { value: new THREE.Color(PALETTE.water.shallow) },
        uFoam: { value: new THREE.Color(PALETTE.water.foam) },
        uOpacity: { value: 0.9 },
        uFade: { value: 1 },
        uWxRain: WX.uWxRain,
        uWxCover: WX.uWxCover,
      },
    ]),
    vertexShader: `
      varying vec2 vUv;
      varying float vShore;
      #include <fog_pars_vertex>
      void main() {
        vUv = uv;
        vShore = color.r;
        vec4 mvPosition = modelViewMatrix * vec4(position, 1.0);
        gl_Position = projectionMatrix * mvPosition;
        #include <fog_vertex>
      }`,
    fragmentShader: `
      uniform float uTime;
      uniform vec3 uDeep;
      uniform vec3 uShallow;
      uniform vec3 uFoam;
      uniform float uOpacity;
      uniform float uFade;
      uniform float uWxRain;
      uniform float uWxCover;
      varying vec2 vUv;
      varying float vShore;
      #include <fog_pars_fragment>
      float wxHash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
      float fadeNoise(vec2 p) { return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715)))); }
      void main() {
        if (uFade < 0.999 && fadeNoise(gl_FragCoord.xy) >= uFade) discard;
        vec2 p = vUv * 1600.0;
        float t = uTime;
        // very soft, long diagonal swell; no blobs
        float w = sin(dot(p, vec2(0.021, 0.013)) + t * 0.5) * 0.5 + 0.5;
        float shallow = clamp(vShore * 1.1, 0.0, 1.0);
        vec3 col = mix(uDeep, uShallow, shallow * 0.85);
        col = mix(col, uShallow, w * 0.08);
        float foam = smoothstep(0.9, 1.0, vShore);
        col = mix(col, uFoam, foam * 0.95);
        if (uWxRain > 0.01) {
          // rain: greyer water with expanding ripple rings
          col = mix(col, vec3(0.45, 0.55, 0.63), 0.3 * uWxRain);
          vec2 g = p / 5.0;
          vec2 id = floor(g);
          vec2 f = fract(g) - 0.5;
          float h = wxHash(id);
          f -= (vec2(wxHash(id + 7.3), wxHash(id + 3.1)) - 0.5) * 0.4;
          float ph = fract(t * 0.9 + h);
          float ring = (1.0 - smoothstep(0.0, 0.05, abs(length(f) - ph * 0.5))) * (1.0 - ph);
          col += ring * 0.35 * step(h, uWxRain * 0.9 + 0.1) * uWxRain;
        }
        col *= 1.0 - 0.18 * uWxCover;
        gl_FragColor = vec4(col, uOpacity);
        #include <tonemapping_fragment>
        #include <colorspace_fragment>
        #include <fog_fragment>
      }`,
    vertexColors: true,
    transparent: true,
    depthWrite: false,
    fog: true,
    polygonOffset: true,
    polygonOffsetFactor: -1,
    polygonOffsetUnits: -1,
  });

  const trees = lambert({}, { wet: 0, snow: 0.6, sway: true }, "city-trees");
  trees.shadowSide = THREE.DoubleSide;

  const overlayFill = new THREE.MeshBasicMaterial({
    vertexColors: true,
    transparent: true,
    opacity: 1,
    depthWrite: false,
    side: THREE.DoubleSide,
    fog: false,
    toneMapped: false,
  });
  const overlayLine = new THREE.LineBasicMaterial({ vertexColors: true, fog: false, toneMapped: false, depthTest: true, transparent: true });
  const boundary = new THREE.LineBasicMaterial({ color: 0xe45a8a, transparent: true, opacity: 0.8, fog: false });

  water.userData.fade = water.uniforms.uFade;
  for (const m of [ground, sidewalks, roads, markings, buildings, trees]) addFade(m);

  // ---- coarse LOD tiers ------------------------------------------------
  const tierGround = addFade(lambert({ polygonOffset: true, polygonOffsetFactor: 2, polygonOffsetUnits: 2 }));
  tierGround.customProgramCacheKey = () => "city-lambert";
  const tierWater = addFade(new THREE.MeshBasicMaterial({ vertexColors: true, polygonOffset: true, polygonOffsetFactor: 1, polygonOffsetUnits: 1 }));
  const ribbon = createRibbonMaterials();

  return { ground, sidewalks, roads, markings, buildings, water, trees, overlayFill, overlayLine, boundary, tierGround, tierWater, ...ribbon };
}

// ---- screen-space ribbons: roads, rivers and borders -------------------------

export const BOUNDARY_HALO = { 2: 0xff4f9a, 4: 0xa86bff, 6: 0xff9a2e, 7: 0x29b6f6, 8: 0x1ea7f2, 9: 0xffc727, 10: 0xffc727 };

const RIBBON_VERT = `
uniform vec2 uRes;
uniform float uMPP;
uniform float uPR;
uniform float uBias;
uniform float uMode;
attribute vec3 prev;
attribute vec3 next;
attribute vec3 prm;
attribute vec4 aCol;
attribute float dist;
varying vec3 vCol;
varying float vAcross;
varying float vDist;
varying float vLevel;
varying float vCore;
float bWidth(float l) {
  if (l < 3.0) return 11.0;
  if (l < 5.0) return 10.0;
  if (l < 6.5) return 9.0;
  if (l < 7.5) return 5.0;
  if (l < 8.5) return 6.0;
  return 5.0;
}
void main() {
  mat4 mvp = projectionMatrix * modelViewMatrix;
  vec4 cp = mvp * vec4(position, 1.0);
  vec4 cq = mvp * vec4(prev, 1.0);
  vec4 cn = mvp * vec4(next, 1.0);
  vec2 sp = cp.xy / cp.w * 0.5 * uRes;
  vec2 sq = cq.xy / cq.w * 0.5 * uRes;
  vec2 sn = cn.xy / cn.w * 0.5 * uRes;
  vec2 d0 = sp - sq;
  vec2 d1 = sn - sp;
  float l0 = length(d0);
  float l1 = length(d1);
  d0 = l0 > 1e-4 ? d0 / l0 : (l1 > 1e-4 ? d1 / l1 : vec2(1.0, 0.0));
  d1 = l1 > 1e-4 ? d1 / l1 : d0;
  vec2 t = d0 + d1;
  float tl = length(t);
  t = tl > 1e-3 ? t / tl : d1;
  vec2 m = vec2(-t.y, t.x);
  vec2 n1 = vec2(-d1.y, d1.x);
  float level = floor(aCol.a * 255.0 + 0.5);
  float halfPx;
  if (uMode > 0.5) {
    float w = bWidth(level);
    halfPx = 0.5 * w * uPR;
    vCore = (w > 7.0 ? 2.2 : 1.6) / w;
  } else {
    halfPx = max(prm.y / uMPP, prm.z * 0.5 * uPR);
    vCore = 0.0;
  }
  float miter = halfPx / max(abs(dot(m, n1)), 0.45);
  vec2 ndc = (sp + m * prm.x * miter) / (0.5 * uRes);
  gl_Position = vec4(ndc * cp.w, cp.z - uBias * cp.w, cp.w);
  vCol = aCol.rgb;
  vAcross = prm.x;
  vDist = dist / uMPP;
  vLevel = level;
}`;

const RIBBON_FRAG = `
uniform float uMode;
uniform float uPR;
uniform float uZoom;
uniform float uFade;
uniform float uOpacity;
uniform vec3 uHalo[11];
varying vec3 vCol;
varying float vAcross;
varying float vDist;
varying float vLevel;
varying float vCore;
float fadeNoise(vec2 p) { return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715)))); }
void main() {
  float a = abs(vAcross);
  if (uMode < 0.5) {
    if (uFade < 0.999 && fadeNoise(gl_FragCoord.xy) >= uFade) discard;
    vec3 col = vCol * mix(0.6, 1.0, 1.0 - smoothstep(0.55, 0.95, a));
    gl_FragColor = vec4(col, 1.0 - smoothstep(0.8, 1.0, a));
  } else {
    float lv = vLevel;
    float vis = 1.0;
    if (lv > 5.5 && lv < 6.5) vis = smoothstep(8.7, 9.3, uZoom);
    else if (lv > 7.5 && lv < 8.5) vis = smoothstep(10.6, 11.2, uZoom);
    else if (lv > 6.5 && lv < 7.5) vis = smoothstep(11.6, 12.2, uZoom);
    else if (lv > 8.5) vis = smoothstep(11.9, 12.5, uZoom);
    float dash = 1.0;
    if (lv > 8.5 || (lv > 6.5 && lv < 7.5)) dash = step(fract(vDist / (16.0 * uPR)), 0.62);
    float core = 1.0 - smoothstep(vCore - 0.1, vCore, a);
    float glow = 1.0 - smoothstep(vCore, 1.0, a);
    glow = glow * glow * 0.85;
    vec3 halo = uHalo[int(clamp(lv, 0.0, 10.0))];
    vec3 col = mix(halo, vec3(1.0), core);
    gl_FragColor = vec4(col, max(core, glow) * vis * dash * uFade * uOpacity);
    if (gl_FragColor.a < 0.01) discard;
  }
  #include <colorspace_fragment>
}`;

function createRibbonMaterials() {
  const shared = {
    uRes: { value: new THREE.Vector2(1, 1) },
    uMPP: { value: 100 },
    uPR: { value: 1 },
    uZoom: { value: 8 },
  };
  const halo = [];
  for (let l = 0; l <= 10; l++) halo.push(new THREE.Color(BOUNDARY_HALO[l] ?? 0xffffff));
  const make = (mode, bias, extra) => {
    const m = new THREE.ShaderMaterial({
      uniforms: {
        ...shared,
        uBias: { value: bias },
        uMode: { value: mode },
        uFade: { value: 1 },
        uOpacity: { value: 1 },
        uHalo: { value: halo },
      },
      vertexShader: RIBBON_VERT,
      fragmentShader: RIBBON_FRAG,
      side: THREE.DoubleSide,
      ...extra,
    });
    m.userData.fade = m.uniforms.uFade;
    return m;
  };
  const ribbonRoad = make(0, 0, { alphaToCoverage: true });
  const ribbonBorder = make(1, 0, { transparent: true, depthWrite: false });
  return { ribbonRoad, ribbonBorder, ribbonShared: shared };
}

// ---- trees: merged low-poly meshes in metres, base at the origin ------------

function part(geo, matrix, hex) {
  const g = geo.index ? geo.toNonIndexed() : geo.clone();
  g.applyMatrix4(matrix);
  const c = new THREE.Color(hex);
  const n = g.attributes.position.count;
  const col = new Float32Array(n * 3);
  for (let i = 0; i < n; i++) {
    col[i * 3] = c.r;
    col[i * 3 + 1] = c.g;
    col[i * 3 + 2] = c.b;
  }
  g.setAttribute("color", new THREE.BufferAttribute(col, 3));
  g.deleteAttribute("uv");
  g.deleteAttribute("normal");
  return g;
}

function merge(parts) {
  let total = 0;
  for (const p of parts) total += p.attributes.position.count;
  const pos = new Float32Array(total * 3);
  const col = new Float32Array(total * 3);
  let o = 0;
  for (const p of parts) {
    pos.set(p.attributes.position.array, o * 3);
    col.set(p.attributes.color.array, o * 3);
    o += p.attributes.position.count;
    p.dispose();
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.BufferAttribute(pos, 3));
  g.setAttribute("color", new THREE.BufferAttribute(col, 3));
  return g;
}

export function createTreeGeometries() {
  const M = new THREE.Matrix4();
  const trunk = (h) => part(new THREE.CylinderGeometry(0.22, 0.32, h, 5, 1), M.clone().makeTranslation(0, h / 2, 0), 0x8a5f3c);

  const blob = merge([
    trunk(1.8),
    part(new THREE.IcosahedronGeometry(2.5, 1), M.clone().compose(new THREE.Vector3(0, 3.8, 0), new THREE.Quaternion(), new THREE.Vector3(1, 0.92, 1)), 0x52b84e),
  ]);
  const pine = merge([
    trunk(1.4),
    part(new THREE.ConeGeometry(2.2, 4.4, 7, 1), M.clone().makeTranslation(0, 3.0, 0), 0x2f8a4a),
    part(new THREE.ConeGeometry(1.6, 3.6, 7, 1), M.clone().makeTranslation(0, 4.9, 0), 0x3a9c55),
  ]);
  const tall = merge([
    trunk(2.4),
    part(new THREE.IcosahedronGeometry(2.0, 1), M.clone().compose(new THREE.Vector3(0, 5.3, 0), new THREE.Quaternion(), new THREE.Vector3(0.85, 1.8, 0.85)), 0x6ec45a),
  ]);
  return [blob, pine, tall];
}
