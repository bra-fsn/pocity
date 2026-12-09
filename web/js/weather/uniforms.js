// Shared weather uniforms and the shader patches that read them. The city
// materials (style.js) import this; fx.js writes the values each frame, so
// every material changes together and smoothly.

import * as THREE from "/js/vendor/three.module.js";

// Tileable fBm value noise, R8. One tile of the texture spans NOISE_PERIOD_M
// (mercator metres) of ground.
export const NOISE_PERIOD_M = 32000;
function makeNoise(size = 256) {
  const data = new Uint8Array(size * size);
  const rnd = (() => { let s = 1234567; return () => ((s = (s * 1664525 + 1013904223) >>> 0) / 4294967296); })();
  const octaves = [[4, 0.5], [8, 0.27], [16, 0.15], [32, 0.08]];
  const acc = new Float32Array(size * size);
  for (const [cells, amp] of octaves) {
    const g = new Float32Array(cells * cells);
    for (let i = 0; i < g.length; i++) g[i] = rnd();
    for (let y = 0; y < size; y++) {
      const fy = (y / size) * cells, y0 = Math.floor(fy), ty = fy - y0, sy = ty * ty * (3 - 2 * ty);
      for (let x = 0; x < size; x++) {
        const fx = (x / size) * cells, x0 = Math.floor(fx), tx = fx - x0, sx = tx * tx * (3 - 2 * tx);
        const a = g[(y0 % cells) * cells + (x0 % cells)];
        const b = g[(y0 % cells) * cells + ((x0 + 1) % cells)];
        const c = g[((y0 + 1) % cells) * cells + (x0 % cells)];
        const d = g[((y0 + 1) % cells) * cells + ((x0 + 1) % cells)];
        acc[y * size + x] += amp * (a + (b - a) * sx + (c - a) * sy + (a - b - c + d) * sx * sy);
      }
    }
  }
  for (let i = 0; i < acc.length; i++) data[i] = Math.max(0, Math.min(255, Math.round(acc[i] * 255)));
  const tex = new THREE.DataTexture(data, size, size, THREE.RedFormat, THREE.UnsignedByteType);
  tex.wrapS = tex.wrapT = THREE.RepeatWrapping;
  tex.magFilter = tex.minFilter = THREE.LinearFilter;
  tex.generateMipmaps = false;
  tex.needsUpdate = true;
  return tex;
}

export const noiseTexture = makeNoise();

// One object per uniform, shared by reference between all programs.
export const WX = {
  uWxTime: { value: 0 },
  uWxWet: { value: 0 }, // 0..1 wet surfaces
  uWxSnow: { value: 0 }, // 0..1 snow cover
  uWxCover: { value: 0 }, // 0..1 cloud cover (area in shadow)
  uWxShadow: { value: 0 }, // darkness of cloud shadow patches
  uWxUV0: { value: new THREE.Vector2() }, // noise uv under the view centre
  uWxScale: { value: 0 }, // noise uv per world unit
  uWxNoise: { value: noiseTexture },
  uWxRain: { value: 0 }, // 0..1 for water ripples
  uWxSway: { value: 0 }, // tree sway amplitude
  uWxWindDir: { value: new THREE.Vector2(1, 0) },
};

const FRAG_DECL = `
uniform float uWxWet;
uniform float uWxSnow;
uniform float uWxCover;
uniform float uWxShadow;
uniform vec2 uWxUV0;
uniform float uWxScale;
uniform sampler2D uWxNoise;
varying vec3 vWxPos;`;

/**
 * Patch a Lambert-based city material. opts: wet / snow = per-material weights
 * (roads shed snow, markings stay clear), shadow = receives cloud shadow,
 * sway = vertex wind sway (trees).
 */
export function patchWeather(shader, { wet = 1, snow = 1, shadow = true, sway = false } = {}) {
  Object.assign(shader.uniforms, WX);
  const f = (n) => n.toFixed(3);
  shader.vertexShader = shader.vertexShader
    .replace("#include <common>", `#include <common>\nvarying vec3 vWxPos;${sway ? "\nuniform float uWxTime; uniform float uWxSway; uniform vec2 uWxWindDir;" : ""}`)
    .replace("#include <begin_vertex>", `#include <begin_vertex>${sway ? `
#ifdef USE_INSTANCING
{
  float ph = instanceMatrix[3].x * 0.37 + instanceMatrix[3].z * 0.53;
  float hh = max(transformed.y, 0.0);
  float amp = uWxSway * hh * hh * 0.011;
  float g = 0.65 + 0.35 * sin(uWxTime * 1.9 + ph) + 0.25 * sin(uWxTime * 3.3 + ph * 1.7);
  vec2 c0 = normalize(instanceMatrix[0].xz + 1e-5);
  vec2 c2 = normalize(instanceMatrix[2].xz + 1e-5);
  vec2 lw = vec2(dot(uWxWindDir, c0), dot(uWxWindDir, c2));
  transformed.xz += lw * amp * g;
}
#endif` : ""}`)
    .replace("#include <project_vertex>", `#include <project_vertex>
{
  vec4 wxp = vec4(transformed, 1.0);
#ifdef USE_INSTANCING
  wxp = instanceMatrix * wxp;
#endif
  vWxPos = (modelMatrix * wxp).xyz;
}`);
  shader.fragmentShader = shader.fragmentShader
    .replace("#include <common>", `#include <common>\n${FRAG_DECL}`)
    .replace("#include <normal_fragment_maps>", `#include <normal_fragment_maps>
float wxUp = clamp(dot(normal, normalize((viewMatrix * vec4(0.0, 1.0, 0.0, 0.0)).xyz)), 0.0, 1.0);
vec2 wxUv = uWxUV0 + vWxPos.xz * uWxScale;
float wxHf = texture2D(uWxNoise, wxUv * 24.0).r;
float wxSnowAmt = uWxSnow * ${f(snow)} * smoothstep(0.5, 0.8, wxUp);
wxSnowAmt = clamp(wxSnowAmt * 1.4 + (wxHf - 0.5) * 0.8 * min(1.0, wxSnowAmt * 4.0), 0.0, 1.0);
diffuseColor.rgb = mix(diffuseColor.rgb, vec3(0.86, 0.9, 0.96), wxSnowAmt);
float wxWetAmt = uWxWet * ${f(wet)} * (1.0 - wxSnowAmt);
diffuseColor.rgb *= 1.0 - 0.4 * wxWetAmt;
float wxPuddle = smoothstep(0.55, 0.68, texture2D(uWxNoise, wxUv * 5.0).r) * wxWetAmt * wxUp;`)
    .replace("#include <opaque_fragment>", `${shadow ? `{
  float wxT = 0.5 - (uWxCover - 0.5) * 0.55;
  float wxM = smoothstep(wxT - 0.05, wxT + 0.05, texture2D(uWxNoise, wxUv).r);
  outgoingLight *= 1.0 - uWxShadow * wxM;
}` : ""}
outgoingLight += vec3(0.5, 0.62, 0.78) * (wxPuddle * 0.3 + wxWetAmt * wxUp * 0.05);
#include <opaque_fragment>`);
}
