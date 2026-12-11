import { messages } from "./messages.js";

const catalog = messages.en;

/** Looks up an English string. Unknown keys are returned as themselves. */
export function t(key) {
  return catalog[key] ?? key;
}
