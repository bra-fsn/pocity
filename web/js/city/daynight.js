// Geographic day and night for the zoomed-out map.
//
// A full-screen multiply pass reconstructs each pixel's ground lon/lat (the
// same inverse projection weather/fx.js uses), computes the sun elevation
// there from the subsolar point, and tints it with a moonlit blue through the
// twilight band. The cloud overlay applies the same tint to its own colour, so
// clouds are not bright white at night. At city zoom the per-view lights take
// over, so the overlay strength fades with the city light blend (no snap).

import * as THREE from "/js/vendor/three.module.js";
import { clock } from "../clock.js";
import { TWILIGHT_BOTTOM_DEG, TWILIGHT_TOP_DEG, subsolarPoint } from "./sun.js";
import { DEFAULT_PITCH, cameraHeight } from "./view.js";

// Tuning: colour multiplied into the ground on the night side. Luminance is
// about 0.4 of day, with a cool blue cast.
export const NIGHT_TINT = [0.38, 0.47, 0.70];

// Shared uniforms (x = sin declination, y = cos declination, z = subsolar lon, w = strength 0..1).
export const NIGHT_UNIFORMS = {
  uSub: { value: new THREE.Vector4(0, 1, 0, 0) },
  uNightTint: { value: new THREE.Vector3(...NIGHT_TINT) },
};

// GLSL: night amount (0 day .. 1 night) for a ground lon/lat in degrees, and the colour multiplier.
export const NIGHT_GLSL = `
uniform vec4 uSub;
uniform vec3 uNightTint;
float nightAt(float lon, float lat) {
  float la = radians(lat);
  float s = uSub.x * sin(la) + uSub.y * cos(la) * cos(radians(lon - uSub.z));
  float el = degrees(asin(clamp(s, -1.0, 1.0)));
  float t = clamp((${TWILIGHT_TOP_DEG.toFixed(1)} - el) / ${(TWILIGHT_TOP_DEG - TWILIGHT_BOTTOM_DEG).toFixed(1)}, 0.0, 1.0);
  return t * t * (3.0 - 2.0 * t);
}
vec3 nightMul(float lon, float lat) {
  return mix(vec3(1.0), uNightTint, nightAt(lon, lat) * uSub.w);
}
`;

// GLSL: ground lon/lat from a pixel's NDC, shared by the overlays.
export const GROUND_GLSL = `
uniform mat4 uInv;
uniform float uGroundY;
uniform float uLon0;
uniform float uN;
uniform float uCy;
bool groundLonLat(vec2 ndc, out float lon, out float lat) {
  vec4 p0 = uInv * vec4(ndc, -1.0, 1.0);
  vec4 p1 = uInv * vec4(ndc, 1.0, 1.0);
  vec3 a = p0.xyz / p0.w;
  vec3 d = p1.xyz / p1.w - a;
  vec3 w = a + d * ((uGroundY - a.y) / d.y);
  lon = uLon0 + w.x / uN * 360.0;
  float my = (uCy + w.z) / uN;
  lat = degrees(atan(sinh(3.14159265 * (1.0 - 2.0 * my))));
  return my > 0.0 && my < 1.0;
}
`;

const VERT = `
varying vec2 vNdc;
void main() {
  vNdc = position.xy;
  gl_Position = vec4(position.xy, 0.0, 1.0);
}`;

const FRAG = `
varying vec2 vNdc;
${GROUND_GLSL}
${NIGHT_GLSL}
void main() {
  float lon;
  float lat;
  if (!groundLonLat(vNdc, lon, lat)) {
    // Beyond the poles: the open-sea sheet, lit like the nearest edge.
    lat = vNdc.y > 0.0 ? 85.0 : -85.0;
    lon = uLon0;
  }
  gl_FragColor = vec4(nightMul(lon, lat), 1.0);
}`;

export function createDayNight({ scene, camera }) {
  const mat = new THREE.ShaderMaterial({
    uniforms: {
      ...NIGHT_UNIFORMS,
      uInv: { value: new THREE.Matrix4() },
      uGroundY: { value: 0 },
      uLon0: { value: 0 },
      uN: { value: 1 },
      uCy: { value: 0 },
    },
    vertexShader: VERT,
    fragmentShader: FRAG,
    transparent: true,
    depthTest: false,
    depthWrite: false,
    // result = destination * tint
    blending: THREE.CustomBlending,
    blendEquation: THREE.AddEquation,
    blendSrc: THREE.ZeroFactor,
    blendDst: THREE.SrcColorFactor,
  });
  const mesh = new THREE.Mesh(new THREE.PlaneGeometry(2, 2), mat);
  mesh.frustumCulled = false;
  mesh.renderOrder = 14; // above terrain and ground, below the cloud overlay (15)
  mesh.visible = false;
  scene.add(mesh);
  let lastKey = "";

  return {
    mesh,
    // strength: 1 on the globe, fading to 0 as the city lights take over.
    update(frame, strength) {
      const k = Math.min(1, Math.max(0, strength));
      const sp = subsolarPoint(clock.now());
      const dec = (sp.latDeg * Math.PI) / 180;
      NIGHT_UNIFORMS.uSub.value.set(Math.sin(dec), Math.cos(dec), sp.lonDeg, k);
      mesh.visible = k > 0.003;
      if (!mesh.visible) return false;
      const u = mat.uniforms;
      u.uLon0.value = frame.lon;
      u.uN.value = 2 ** frame.dataZoom;
      u.uCy.value = frame.cy;
      u.uGroundY.value = camera.position.y - cameraHeight(frame.pitch ?? DEFAULT_PITCH);
      u.uInv.value.copy(camera.matrixWorld).multiply(camera.projectionMatrixInverse);
      // The terminator moves ~15 deg/hour: ask for a repaint every ~25 s (0.1 deg).
      const key = `${Math.round(sp.lonDeg * 10)}|${Math.round(sp.latDeg * 10)}|${k.toFixed(3)}`;
      const changed = key !== lastKey;
      lastKey = key;
      return changed;
    },
  };
}
