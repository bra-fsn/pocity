// Stand-in for T21's renderFace(seed, mood) until web/js/game/panels/face.js exists.
// A small coloured figure: fixed palettes, expression from mood, no uploads.

const SKIN = ["#f3c7a6", "#e0ac8a", "#c68642", "#8d5524", "#f6d7c3"];
const HAIR = ["#2b2118", "#6b3a22", "#c4552a", "#e6b15a", "#1d3a6e", "#222"];
const CLOTH = ["#3a8dde", "#3bb273", "#e07a3d", "#7a5ea8", "#d4556a"];

function mix(seed, n) {
  const x = (Math.imul(seed >>> 0, 1664525) + 1013904223) >>> 0;
  return { v: x % n, next: x };
}

/**
 * @param {number|string} seed
 * @param {string} [mood]
 * @returns {string} SVG markup
 */
export function renderFace(seed, mood) {
  const n = typeof seed === "number" ? seed : hash(String(seed ?? "0"));
  const a = mix(n || 1, SKIN.length);
  const b = mix(a.next, HAIR.length);
  const c = mix(b.next, CLOTH.length);
  const skin = SKIN[a.v];
  const hair = HAIR[b.v];
  const cloth = CLOTH[c.v];
  const m = mood || "content";
  const eyes = eyePair(m);
  const mouth = mouthPath(m);
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 80" width="64" height="80">` +
    `<rect x="16" y="46" width="32" height="28" rx="10" fill="${cloth}"/>` +
    `<circle cx="32" cy="28" r="18" fill="${skin}"/>` +
    `<path d="M16 26c2-14 30-14 32 0c-4-8-28-8-32 0z" fill="${hair}"/>` +
    eyes +
    mouth +
    `</svg>`
  );
}

function eyePair(mood) {
  if (mood === "tired" || mood === "asleep") {
    return `<path d="M22 30h8M34 30h8" stroke="#2a241c" stroke-width="2" fill="none" stroke-linecap="round"/>`;
  }
  if (mood === "grumpy") {
    return `<path d="M22 26l8 4M42 26l-8 4" stroke="#2a241c" stroke-width="2" fill="none"/>` +
      `<circle cx="26" cy="32" r="2" fill="#2a241c"/><circle cx="38" cy="32" r="2" fill="#2a241c"/>`;
  }
  const r = mood === "happy" ? 2.4 : 2;
  return `<circle cx="26" cy="30" r="${r}" fill="#2a241c"/><circle cx="38" cy="30" r="${r}" fill="#2a241c"/>`;
}

function mouthPath(mood) {
  if (mood === "happy") return `<path d="M24 38c3 6 13 6 16 0" stroke="#a33b4a" stroke-width="2" fill="none" stroke-linecap="round"/>`;
  if (mood === "hungry") return `<ellipse cx="32" cy="40" rx="5" ry="4" fill="#a33b4a"/>`;
  if (mood === "grumpy") return `<path d="M24 42c3-5 13-5 16 0" stroke="#a33b4a" stroke-width="2" fill="none" stroke-linecap="round"/>`;
  if (mood === "bored") return `<path d="M26 40h12" stroke="#a33b4a" stroke-width="2" stroke-linecap="round"/>`;
  if (mood === "tired" || mood === "asleep") return `<path d="M27 40h10" stroke="#a33b4a" stroke-width="2" stroke-linecap="round"/>`;
  return `<path d="M26 38c2 3 10 3 12 0" stroke="#a33b4a" stroke-width="2" fill="none" stroke-linecap="round"/>`;
}

function hash(s) {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}
