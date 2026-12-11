// Weather rendering. Reads the view-centre sample, smooths it, and drives:
//   - shared shader uniforms (wet roads, snow cover, cloud shadows, tree sway,
//     water ripples; see uniforms.js)
//   - city lighting and fog (city.setWeatherLook)
//   - screen-space rain and snow particles (GPU animated, one draw each)
//   - lightning flashes
//   - the zoomed-out cloud and precipitation overlay (frame textures on the GPU)
// Everything eases toward its target, so changing place or hour never pops.

import * as THREE from "/js/vendor/three.module.js";
import { clock } from "../clock.js";
import { GRID, PRECIP_REF, PRECIP_MAX, TYPE } from "./codec.js";
import { NOISE_PERIOD_M, WX, noiseTexture } from "./uniforms.js";
import { NIGHT_GLSL, NIGHT_UNIFORMS } from "../city/daynight.js";
import { DEFAULT_PITCH, cameraHeight } from "../city/view.js";

const EQUATOR_M = 40075016.686;
const ANIM_MS = 33; // particles, lightning, sway: <= 30 fps
const DRIFT_MS = 83; // cloud shadow drift: ~12 fps
const LOWFX_KEY = "pocity.lowfx";
const RAIN_MAX = 4200;
const SNOW_MAX = 2600;

const sstep = (x, a, b) => {
  const t = Math.min(1, Math.max(0, (x - a) / (b - a)));
  return t * t * (3 - 2 * t);
};
const lerp = (a, b, t) => a + (b - a) * t;

// ---- particles ---------------------------------------------------------------

const PARTICLE_VERT = `
uniform vec2 uRes;
uniform float uTime;
uniform float uInt;
uniform float uSlant;
uniform float uPR;
attribute vec4 aSeed;
varying vec2 vPos;
varying float vK;
varying float vLayer;
#ifdef SNOW
float tri(float x) { return abs(fract(x) - 0.5) * 2.0; }
#endif
void main() {
  float layer = aSeed.z;
  float cycle = uRes.y + 120.0;
  vK = clamp((uInt - aSeed.w) * 6.0, 0.0, 1.0);
  vLayer = layer;
  vPos = position.xy;
#ifdef SNOW
  float speed = mix(45.0, 130.0, layer);
  float size = mix(4.0, 11.0, layer);
  float yu = aSeed.y * cycle + uTime * speed;
  float y = mod(yu, cycle) - 60.0;
  float sway = sin(uTime * (0.7 + aSeed.x * 1.3) + aSeed.y * 40.0) * mix(8.0, 26.0, layer);
  float x = mod(aSeed.x * (uRes.x + 80.0) + uSlant * yu * 0.5 + sway, uRes.x + 80.0) - 40.0;
  vec2 p = vec2(x, y) + position.xy * size * 0.5;
#else
  float speed = mix(820.0, 1500.0, layer);
  float len = mix(16.0, 38.0, layer);
  float yu = aSeed.y * cycle + uTime * speed;
  float y = mod(yu, cycle) - 60.0;
  float x = mod(aSeed.x * (uRes.x + 120.0) + uSlant * yu, uRes.x + 120.0) - 60.0;
  vec2 dir = normalize(vec2(uSlant, 1.0));
  vec2 perp = vec2(dir.y, -dir.x);
  float wpx = mix(1.8, 3.2, layer);
  vec2 p = vec2(x, y) + dir * len * (position.y - 1.0) + perp * position.x * wpx * 0.5;
#endif
  gl_Position = vec4(p.x / uRes.x * 2.0 - 1.0, 1.0 - p.y / uRes.y * 2.0, 0.0, 1.0);
}`;

const RAIN_FRAG = `
uniform float uAlpha;
varying vec2 vPos;
varying float vK;
varying float vLayer;
void main() {
  float a = (1.0 - abs(vPos.x)) * smoothstep(0.0, 0.7, vPos.y);
  a *= vK * uAlpha * mix(0.6, 0.95, vLayer);
  if (a < 0.01) discard;
  gl_FragColor = vec4(0.66, 0.78, 0.94, a);
}`;

const SNOW_FRAG = `
uniform float uAlpha;
varying vec2 vPos;
varying float vK;
varying float vLayer;
void main() {
  float l = length(vPos);
  float a = (1.0 - smoothstep(0.55, 1.0, l)) * vK * uAlpha * mix(0.75, 1.0, vLayer);
  if (a < 0.01) discard;
  gl_FragColor = vec4(mix(vec3(1.0), vec3(0.66, 0.76, 0.9), smoothstep(0.4, 0.95, l)), a);
}`;

function makeParticles(max, snow) {
  const g = new THREE.InstancedBufferGeometry();
  g.setAttribute("position", new THREE.BufferAttribute(new Float32Array(snow ? [-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0] : [-1, 0, 0, 1, 0, 0, 1, 1, 0, -1, 1, 0]), 3));
  g.setIndex([0, 1, 2, 0, 2, 3]);
  const seed = new Float32Array(max * 4);
  let s = snow ? 99991 : 12345;
  const rnd = () => ((s = (s * 1664525 + 1013904223) >>> 0) / 4294967296);
  for (let i = 0; i < max; i++) {
    seed[i * 4] = rnd();
    seed[i * 4 + 1] = rnd();
    seed[i * 4 + 2] = Math.pow(rnd(), 0.8);
    seed[i * 4 + 3] = i / max; // rank: drop i exists once intensity > i / max
  }
  g.setAttribute("aSeed", new THREE.InstancedBufferAttribute(seed, 4));
  g.instanceCount = 0;
  const m = new THREE.ShaderMaterial({
    uniforms: {
      uRes: { value: new THREE.Vector2(1, 1) },
      uTime: { value: 0 },
      uInt: { value: 0 },
      uSlant: { value: 0 },
      uPR: { value: 1 },
      uAlpha: { value: 1 },
    },
    defines: snow ? { SNOW: 1 } : {},
    vertexShader: PARTICLE_VERT,
    fragmentShader: snow ? SNOW_FRAG : RAIN_FRAG,
    transparent: true,
    side: THREE.DoubleSide,
    depthTest: false,
    depthWrite: false,
  });
  const mesh = new THREE.Mesh(g, m);
  mesh.frustumCulled = false;
  mesh.renderOrder = 30;
  mesh.visible = false;
  return mesh;
}

// ---- zoomed-out overlay ---------------------------------------------------------

const OVERLAY_VERT = `
varying vec2 vNdc;
void main() {
  vNdc = position.xy;
  gl_Position = vec4(position.xy, 0.0, 1.0);
}`;

const OVERLAY_FRAG = `
${NIGHT_GLSL}
uniform mat4 uInv;
uniform float uGroundY;
uniform float uLon0;
uniform float uN;
uniform float uCy;
uniform float uMix;
uniform float uAlpha;
uniform float uLogMax;
uniform sampler2D uA0;
uniform sampler2D uA1;
uniform sampler2D uNoise;
varying vec2 vNdc;
void main() {
  vec4 p0 = uInv * vec4(vNdc, -1.0, 1.0);
  vec4 p1 = uInv * vec4(vNdc, 1.0, 1.0);
  vec3 a = p0.xyz / p0.w;
  vec3 d = p1.xyz / p1.w - a;
  vec3 w = a + d * ((uGroundY - a.y) / d.y);
  float lon = uLon0 + w.x / uN * 360.0;
  float my = (uCy + w.z) / uN;
  if (my <= 0.0 || my >= 1.0) discard;
  float lat = degrees(atan(sinh(3.14159265 * (1.0 - 2.0 * my))));
  vec2 uv = vec2(((lon + 180.0) * 4.0 + 0.5) / 1440.0, ((90.0 - lat) * 4.0 + 0.5) / 721.0);
  vec4 s = mix(texture2D(uA0, uv), texture2D(uA1, uv), uMix);
  float cloud = s.r;
  float precip = ${PRECIP_REF.toFixed(2)} * (exp(s.g * uLogMax) - 1.0);
  float temp = s.b * 100.0 - 50.0;
  vec2 g = vec2(lon / 360.0, my);
  float n1 = texture2D(uNoise, g * 18.0).r;
  float n2 = texture2D(uNoise, g * 70.0 + 0.37).r;
  float n3 = texture2D(uNoise, g * 260.0 + 0.71).r;
  float c = cloud + (n1 - 0.5) * 0.7 + (n2 - 0.5) * 0.45 + (n3 - 0.5) * 0.18;
  float ca = smoothstep(0.50, 0.85, c);
  float body = smoothstep(0.55, 1.0, c + (n2 - 0.5) * 0.4);
  vec3 cloudCol = mix(vec3(0.66, 0.73, 0.84), vec3(1.0), body);
  float pr = precip * (0.55 + 0.9 * n2);
  float pa = smoothstep(0.02, 0.35, pr) * smoothstep(0.1, 0.6, c);
  float heavy = smoothstep(0.3, 6.0, precip);
  vec3 rain = mix(vec3(0.45, 0.78, 1.0), vec3(0.45, 0.35, 0.95), heavy);
  vec3 snow = mix(vec3(0.92, 0.95, 1.0), vec3(0.68, 0.74, 1.0), heavy);
  vec3 pcol = mix(rain, snow, smoothstep(1.0, -0.5, temp));
  vec3 col = mix(cloudCol, pcol, pa);
  col *= nightMul(lon, lat); // clouds are not bright white at night
  // Thin cloud and light rain stay see-through so the land shows under them.
  float alpha = max(ca * 0.42, pa * 0.55) * uAlpha;
  if (alpha < 0.004) discard;
  gl_FragColor = vec4(col, alpha);
}`;

function makeOverlay() {
  const g = new THREE.PlaneGeometry(2, 2);
  const blank = new THREE.DataTexture(new Uint8Array([0, 0, 0, 0]), 1, 1);
  blank.needsUpdate = true;
  const m = new THREE.ShaderMaterial({
    uniforms: {
      ...NIGHT_UNIFORMS,
      uInv: { value: new THREE.Matrix4() },
      uGroundY: { value: 0 },
      uLon0: { value: 0 },
      uN: { value: 1 },
      uCy: { value: 0 },
      uMix: { value: 0 },
      uAlpha: { value: 0 },
      uLogMax: { value: Math.log1p(PRECIP_MAX / PRECIP_REF) },
      uA0: { value: blank },
      uA1: { value: blank },
      uNoise: { value: noiseTexture },
    },
    vertexShader: OVERLAY_VERT,
    fragmentShader: OVERLAY_FRAG,
    transparent: true,
    depthTest: false,
    depthWrite: false,
  });
  const mesh = new THREE.Mesh(g, m);
  mesh.frustumCulled = false;
  mesh.renderOrder = 15; // above terrain and ground, below labels
  mesh.visible = false;
  return mesh;
}

function frameTexture(data) {
  const t = new THREE.DataTexture(data, GRID.w, GRID.h, THREE.RGBAFormat, THREE.UnsignedByteType);
  t.wrapS = THREE.RepeatWrapping;
  t.wrapT = THREE.ClampToEdgeWrapping;
  t.magFilter = t.minFilter = THREE.LinearFilter;
  t.generateMipmaps = false;
  t.needsUpdate = true;
  return t;
}

// ---- manager -------------------------------------------------------------------------

export function createWeatherFx({ scene, camera, renderer, weather, city }) {
  let lowFx = false;
  try { lowFx = localStorage.getItem(LOWFX_KEY) === "1"; } catch { /* storage unavailable */ }

  const rain = makeParticles(RAIN_MAX, false);
  const snow = makeParticles(SNOW_MAX, true);
  const overlay = makeOverlay();
  scene.add(rain, snow, overlay);

  // smoothed state
  const S = {
    cloud: 0, precip: 0, rain: 0, snow: 0, wet: 0, cover: 0, vis: 20000,
    thunder: 0, wu: 0, wv: 0, temp: 15,
  };
  let target = null; // last sample
  let lastSample = 0;
  let lastNow = 0;
  let lastSig = "";
  let lastAnim = 0;
  let lastDrift = 0;
  let animating = false;
  let drifting = false;
  let drift = { x: 0, y: 0 };
  let flashAt = 0;
  let flashNext = 0;
  let flash = 0;
  let texId = "";
  let tex0 = null, tex1 = null;
  let needRender = true;
  const look = {
    k: { hemi: 1, sun: 1, fill: 1 }, tint: 0, flash: 0, shadowK: 1, fogAmt: 0, fogColor: new THREE.Color(0xd7e6f0),
  };
  // visibility (m) -> 0..1 fog amount, eased: none above 10 km, light haze
  // 2-5 km (~0.1-0.3), full (capped in the city renderer) below 500 m.
  const FOG_PTS = [[500, 1], [1000, 0.62], [2000, 0.3], [5000, 0.1], [10000, 0]];
  const fogCurve = (vis) => {
    if (vis >= FOG_PTS[FOG_PTS.length - 1][0]) return 0;
    if (vis <= FOG_PTS[0][0]) return 1;
    for (let i = 1; i < FOG_PTS.length; i++) {
      if (vis <= FOG_PTS[i][0]) {
        const [x0, y0] = FOG_PTS[i - 1];
        const [x1, y1] = FOG_PTS[i];
        const t = (vis - x0) / (x1 - x0);
        return y0 + (y1 - y0) * t * t * (3 - 2 * t);
      }
    }
    return 0;
  };
  const FOG_CLEAR = new THREE.Color(0xc4d3de);
  const FOG_GREY = new THREE.Color(0xa9b4bf);
  const FOG_SNOW = new THREE.Color(0xc9d1d9);

  function sampleTarget(frame) {
    const s = weather.sample(frame.lon, frame.lat, clock.liveNow());
    if (!s) {
      target = { cloud: 0, precip: 0, type: 0, tempC: 15, wind: { u: 0, v: 0 }, vis: 20000, thunder: 0 };
      return;
    }
    target = s;
  }

  function update(frame, now) {
    const dt = Math.min(0.25, Math.max(0, (now - lastNow) / 1000));
    lastNow = now;
    if (!target || now - lastSample > 250) {
      lastSample = now;
      sampleTarget(frame);
    }
    const T = target;
    const Z = frame.zoom;
    const cityF = sstep(Z, 12.6, 14.0);
    const snowing = T.type === TYPE.SNOW || (T.type === TYPE.FREEZING && T.tempC < 0.5);
    const wetting = T.precip >= 0.05;
    const rainT = wetting && !snowing ? sstep(T.precip, 0.04, 5) : 0;
    const snowT = wetting && snowing ? sstep(T.precip, 0.03, 1.8) : 0;
    // Snow cover builds over real hours once the game tracks it; for now it
    // follows the current sample: snowing, or hard frost after snow weather.
    const coverT = snowT > 0 ? 0.55 + 0.45 * snowT : T.tempC < -2 && T.cloud > 0.6 ? 0.3 : 0;
    const wetT = rainT > 0 ? 0.55 + 0.45 * rainT : T.tempC < 0.5 ? 0 : S.wet; // dries out slowly below
    const k = 1 - Math.exp(-dt / 1.6);
    S.cloud += (T.cloud - S.cloud) * k;
    S.precip += (T.precip - S.precip) * k;
    S.rain += (rainT - S.rain) * k;
    S.snow += (snowT - S.snow) * k;
    S.cover += (coverT - S.cover) * (1 - Math.exp(-dt / 3));
    S.wet += (wetT - S.wet) * (1 - Math.exp(-dt / (rainT > 0 ? 3 : 25)));
    S.vis += (T.vis - S.vis) * k;
    S.thunder += (T.thunder - S.thunder) * k;
    S.wu += (T.wind.u - S.wu) * k;
    S.wv += (T.wind.v - S.wv) * k;
    S.temp += (T.tempC - S.temp) * k;

    const windSp = Math.hypot(S.wu, S.wv);

    // ---- lightning
    if (S.thunder > 0.25 && S.precip > 0.3 && cityF > 0.1) {
      if (!flashNext) flashNext = now + 1500 + Math.random() * 3000;
      if (now >= flashNext) {
        flashAt = now;
        flashNext = now + (5000 + Math.random() * 14000) / Math.min(1, S.thunder + 0.2);
      }
    } else flashNext = 0;
    const ft = now - flashAt;
    flash = flashAt && ft < 420 ? (ft < 90 ? 1 : ft < 160 ? 0.15 : ft < 230 ? 0.85 * Math.exp(-(ft - 160) / 120) : 0.4 * Math.exp(-(ft - 230) / 90)) : 0;

    // ---- uniforms
    const overcast = sstep(S.cloud, 0.35, 1.0);
    const patchy = sstep(S.cloud, 0.04, 0.2) * (1 - sstep(S.cloud, 0.8, 0.98));
    WX.uWxWet.value = S.wet;
    WX.uWxSnow.value = S.cover;
    WX.uWxCover.value = S.cloud;
    WX.uWxShadow.value = 0.38 * patchy * cityF;
    WX.uWxRain.value = S.rain;
    WX.uWxSway.value = sstep(windSp, 2.5, 14) * 1.4 * cityF;
    const wl = Math.hypot(S.wu, S.wv) || 1;
    WX.uWxWindDir.value.set(S.wu / wl, -S.wv / wl);
    WX.uWxTime.value = now / 1000;

    // noise position: anchored to the ground, drifting with the wind
    const unit = EQUATOR_M / 2 ** frame.dataZoom; // mercator metres per world unit
    const P = NOISE_PERIOD_M;
    if (WX.uWxShadow.value > 0.01) {
      const speed = 6; // visual drift: wind m/s x this
      drift.x += (S.wu * speed * dt) / P;
      drift.y += (-S.wv * speed * dt) / P;
      drift.x -= Math.floor(drift.x);
      drift.y -= Math.floor(drift.y);
    }
    const mx = ((frame.cx * unit) / P) % 1;
    const my = ((frame.cy * unit) / P) % 1;
    WX.uWxUV0.value.set(mx - drift.x, my - drift.y);
    WX.uWxScale.value = unit / P;

    // ---- lighting look
    const precipDark = Math.min(1, S.precip / 6) * 0.25;
    look.k.sun = Math.max(0.1, 1 - 0.82 * Math.pow(S.cloud, 1.6) - precipDark);
    look.k.hemi = 1 - 0.14 * overcast - precipDark * 0.5;
    look.k.fill = look.k.hemi;
    look.tint = overcast * 0.55;
    look.flash = flash;
    look.shadowK = 1 - 0.92 * overcast;
    look.fogAmt = fogCurve(S.vis);
    look.fogColor.copy(FOG_CLEAR).lerp(FOG_GREY, overcast).lerp(FOG_SNOW, S.cover * 0.5);
    city.setWeatherLook(look);

    // ---- particles (screen space)
    const dpr = renderer.getPixelRatio();
    const w = frame.canvasHeight * frame.aspect; // css px
    const h = frame.canvasHeight;
    const area = w * h;
    const cam = camera.matrixWorld.elements;
    const slant = Math.max(-0.7, Math.min(0.7, (S.wu * cam[0] + -S.wv * cam[2]) * 0.035));
    const lowK = lowFx ? 0 : 1;
    const setP = (mesh, intensity, max, density, extra) => {
      const I = intensity * cityF * lowK;
      mesh.visible = I > 0.004;
      if (!mesh.visible) return;
      const u = mesh.material.uniforms;
      u.uRes.value.set(w, h);
      u.uTime.value = now / 1000;
      u.uInt.value = Math.min(1, I);
      u.uSlant.value = extra;
      u.uAlpha.value = 1;
      mesh.geometry.instanceCount = Math.min(max, Math.ceil(Math.min(1, I) * Math.min(1, area / density) * max) + 1);
      // rank fade uses uInt in 0..1 of the allocated count; rescale to what is drawn
      u.uInt.value = Math.min(1, I) * Math.min(1, area / density);
    };
    setP(rain, S.rain, RAIN_MAX, 1.1e6 * 0.9, slant);
    setP(snow, S.snow, SNOW_MAX, 1.1e6 * 1.4, slant * 0.5);
    const particles = rain.visible || snow.visible;

    // ---- zoomed-out overlay
    const gf = weather.gpuFrames();
    if (gf && gf.id !== texId) {
      texId = gf.id;
      tex0?.dispose();
      tex1?.dispose();
      tex0 = frameTexture(gf.a0);
      tex1 = gf.a1 === gf.a0 ? tex0 : frameTexture(gf.a1);
      overlay.material.uniforms.uA0.value = tex0;
      overlay.material.uniforms.uA1.value = tex1;
      needRender = true;
    }
    const ou = overlay.material.uniforms;
    const oa = gf ? 1 - sstep(Z, 11.8, 13.0) : 0;
    overlay.visible = oa > 0.003;
    if (overlay.visible) {
      const mix = gf.t1 > gf.t0 ? Math.min(1, Math.max(0, (clock.liveNow() - gf.t0) / (gf.t1 - gf.t0))) : 0;
      ou.uMix.value = mix;
      ou.uAlpha.value = oa;
      ou.uLon0.value = frame.lon;
      ou.uN.value = 2 ** frame.dataZoom;
      ou.uCy.value = frame.cy;
      ou.uGroundY.value = camera.position.y - cameraHeight(frame.pitch ?? DEFAULT_PITCH);
      ou.uInv.value.copy(camera.matrixWorld).multiply(camera.projectionMatrixInverse);
    }

    // ---- what needs a render
    drifting = WX.uWxShadow.value > 0.01 && windSp > 0.3;
    const swaying = WX.uWxSway.value > 0.02;
    animating = particles || flash > 0 || swaying;
    const sig = [
      S.wet, S.cover, S.cloud, S.rain, S.snow, S.vis, S.precip, flash, overcast,
      ou.uMix.value, ou.uAlpha.value, frame.lon, frame.lat, frame.zoom, frame.azimuth, frame.pitch, texId,
    ].map((v) => (typeof v === "number" ? Math.round(v * 400) : v)).join("|");
    if (sig !== lastSig) {
      lastSig = sig;
      needRender = true;
    }
  }

  return {
    update,
    // true when something changed or an animated effect is due a frame
    takeDirty(now) {
      if (needRender) {
        needRender = false;
        return true;
      }
      if (animating && now - lastAnim >= ANIM_MS) {
        lastAnim = now;
        return true;
      }
      if (drifting && now - lastDrift >= DRIFT_MS) {
        lastDrift = now;
        return true;
      }
      return false;
    },
    get lowEffects() { return lowFx; },
    setLowEffects(v) {
      lowFx = !!v;
      try { localStorage.setItem(LOWFX_KEY, lowFx ? "1" : "0"); } catch { /* storage unavailable */ }
      needRender = true;
    },
    state: () => ({ ...S, flash, animating, drifting, rainShown: rain.visible, snowShown: snow.visible, overlay: overlay.visible, lowFx }),
  };
}
