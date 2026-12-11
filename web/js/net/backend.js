// Which backend the page talks to. Pure, so node can test it.
// The mock (fake world, fake magic link) is a local demo tool only: it needs
// the explicit ?mock switch AND a development host. A production outage never
// swaps in a fake game.

/** True for localhost, loopback addresses and *.localhost names. */
export function isDevHost(hostname) {
  const h = String(hostname || "").toLowerCase().replace(/^\[|\]$/g, "");
  return h === "localhost" || h === "127.0.0.1" || h === "::1" || h.endsWith(".localhost");
}

/** `search` is location.search, `hostname` is location.hostname. */
export function mockAllowed(search, hostname) {
  let wants = false;
  try { wants = new URLSearchParams(search || "").has("mock"); } catch { wants = false; }
  return wants && isDevHost(hostname);
}

/** Next probe delay after an outage: 2s doubling to 60s, with +-50% jitter. */
export function probeDelay(attempt, rand = Math.random) {
  const base = Math.min(60000, 2000 * 2 ** Math.max(0, attempt));
  return Math.round(base * (0.5 + rand()));
}
