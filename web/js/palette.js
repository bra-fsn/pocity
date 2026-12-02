import * as THREE from "/js/vendor/three.module.js";

// Hypsometric and bathymetric stops, in sRGB 0–255. Sea level is sand,
// so the shoreline reads against both deep water and lowland green.
const STOPS = [
  [-11000, [5, 16, 46]],
  [-7000, [8, 34, 82]],
  [-4000, [12, 64, 124]],
  [-2000, [16, 98, 158]],
  [-700, [20, 132, 176]],
  [-180, [34, 166, 186]],
  [-40, [96, 198, 196]],
  [0, [214, 196, 146]],
  [30, [176, 190, 114]],
  [180, [98, 158, 74]],
  [700, [64, 124, 64]],
  [1400, [132, 140, 76]],
  [2100, [158, 126, 84]],
  [3000, [136, 112, 98]],
  [4100, [176, 170, 162]],
  [5200, [232, 234, 238]],
  [9000, [255, 255, 255]],
];

const tmp = new THREE.Color();

function ramp(meters) {
  if (meters <= STOPS[0][0]) return STOPS[0][1];
  const last = STOPS[STOPS.length - 1];
  if (meters >= last[0]) return last[1];
  for (let i = 1; i < STOPS.length; i++) {
    const [e1, c1] = STOPS[i];
    if (meters <= e1) {
      const [e0, c0] = STOPS[i - 1];
      const t = (meters - e0) / (e1 - e0);
      return [
        c0[0] + (c1[0] - c0[0]) * t,
        c0[1] + (c1[1] - c0[1]) * t,
        c0[2] + (c1[2] - c0[2]) * t,
      ];
    }
  }
  return last[1];
}

function mix(a, b, t) {
  return [
    a[0] + (b[0] - a[0]) * t,
    a[1] + (b[1] - a[1]) * t,
    a[2] + (b[2] - a[2]) * t,
  ];
}

// Writes a linear-working-space color into `out` at float index `i`.
export function writeVertexColor(out, i, meters, lat) {
  let rgb = ramp(meters);
  if (meters > 0 && Math.abs(lat) > 58) {
    const polar = Math.min(1, (Math.abs(lat) - 58) / 16);
    const ice = Math.max(polar * 0.82, polar * Math.min(1, meters / 1200));
    rgb = mix(rgb, [246, 248, 250], ice);
  }
  tmp.setRGB(rgb[0] / 255, rgb[1] / 255, rgb[2] / 255, THREE.SRGBColorSpace);
  out[i] = tmp.r;
  out[i + 1] = tmp.g;
  out[i + 2] = tmp.b;
}
