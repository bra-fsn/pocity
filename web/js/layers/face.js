// Prefer T21's procedural face. Until that module exists, use the local fallback.
import { renderFace as fallbackFace } from "./face-fallback.js";

let impl = fallbackFace;

/** @param {number|string} seed @param {string} [mood] @returns {string} */
export function renderFace(seed, mood) {
  return impl(seed, mood);
}

export function faceIsFallback() {
  return impl === fallbackFace;
}

/** Resolve once. A missing panels/face.js rejects and we keep the fallback. */
export function bindFace() {
  return import("../game/panels/face.js")
    .then((mod) => {
      if (mod && typeof mod.renderFace === "function") impl = mod.renderFace;
    })
    .catch(() => { /* T21 has not landed */ });
}
