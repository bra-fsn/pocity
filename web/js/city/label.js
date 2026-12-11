// Map label choice, shared by the main thread and the city workers.
// Pure: no DOM, no fetch. i18n.js re-exports it as mapLabel().
//   name:<lang>, then name_int, then name:latin, then name.

const LANGS = new Set(["en", "hu", "de", "es", "fr", "pt", "ja"]);

let current = "en";

function hasText(v) {
  return v != null && String(v).trim() !== "";
}

/** Set the language used when labelName() is called without one (worker side). */
export function setLabelLang(lang) {
  const b = String(lang || "").toLowerCase().split(/[-_]/)[0];
  current = LANGS.has(b) ? b : "en";
}

export function getLabelLang() {
  return current;
}

export function labelName(props, lang = current) {
  if (!props || typeof props !== "object") return "";
  const b = String(lang || "").toLowerCase().split(/[-_]/)[0];
  const code = LANGS.has(b) ? b : current;
  const keys = [`name:${code}`, "name_int", "name:latin", "name"];
  for (const k of keys) if (hasText(props[k])) return String(props[k]);
  return "";
}
