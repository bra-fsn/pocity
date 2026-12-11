# 26 — Landing gate, IP location and the business page

**Wave:** 5 (after T19 and T12).
**Depends on:** T19 (HUD, auth modal, store), T11 (API foundation), T01 (edge).
**Owns:**
- `web/js/game/gate.js` (new), `web/business/**` (new);
- the gate hooks in `web/index.html`, `web/js/main.js` and `web/css/`;
- the new keys in `web/locales/*.json`;
- `crates/api/src/routes/geo.rs` and `crates/api/src/geo/**` (new);
- the `geoip` init job in `compose.yaml` and the `/business` route in
  `deploy/local/nginx/nginx.conf`.

## Goal

`terrastead.world` still opens on the **live world at the visitor's
city**, but the first view is a dimmed, slowly orbiting map with the
motto and two glowing choices. One click on "I'm a player" removes the
dim and drops the visitor into the game as a spectator, exactly as
before. "I'm a business" leads to the business information page. Signed-in
players never see the gate.

Why: the game pays for itself through Citizen+ and Landmarks (see
"Monetization" in [docs/explanation/game-design.md](../../../explanation/game-design.md)). Businesses
are the paying side, so they need their own door on the very first
screen. Players still reach a live map in one click, with no sign-up
wall.

## Spec

### 1. The gate (`gate.js`)

- **Layout:** the map renders behind the gate as normal, at the IP
  location (section 3), with a dark vignette (about 55% black at the
  edges, 35% in the centre) and a slow camera orbit (one turn in about
  4 minutes; none with `prefers-reduced-motion`).
- **Content**, centred, all text through i18n keys:
  - the wordmark "Terrastead" and the motto **"Play the world."**;
  - one line under it: the city name from the IP location ("Live now in
    Budapest"), and, when `/world/snap/index.json` loads, "N cities,
    M residents" summed from it. Hide the line's numbers if the index
    fails;
  - two large glowing buttons: **"I'm a player"** (primary) and **"I'm a
    business"**;
  - a small "Already have an account? Sign in" link, which opens the
    existing T19 sign-in modal;
  - the language picker (the existing `bindLanguageSelect`), top right.
- **"I'm a player":** fade the gate out (300 ms), stop the orbit, give
  the controls back, and continue in spectator mode exactly as T19
  defines it. Remember the choice in `localStorage` (`terra.gate =
  "player"`, in try/catch).
- **"I'm a business":** navigate to the business page URL. It comes from
  the public config (`business_url`), defaulting to `/business/`. In
  production it is `https://business.terrastead.world/`.
- **When the gate is skipped** (the game starts directly):
  - the visitor is signed in (`store.get().me` is set after the first
    `/me` call; show nothing until `/me` has answered, at most 1.5 s,
    then show the gate if still unknown);
  - `terra.gate === "player"` is stored;
  - the URL is a deep link: `?plot=`, `?city=`, a `#@lon,lat,z` hash,
    `?admin_pick=1`, or `?gate=0`;
  - `?gate=1` forces the gate (for testing and marketing links).
- **Accessibility:** the gate is a `role="dialog"` with focus on the
  primary button. Enter picks player, and Esc also picks player. The
  map is inert while the gate is up.
- **Mobile:** buttons stack full-width; the orbit runs at half speed.
- **Cost:** the gate adds no request beyond the snapshot index, which is
  a CDN-cached static file.

### 2. The business page (`web/business/`)

- A static, indexable HTML page (no WebGL), sharing `app.css` tokens and
  `i18n.js`. All text comes from new `business.*` locale keys in all 7
  locales. The copy is adapted from
  [docs/explanation/business-landmarks.md](../../../explanation/business-landmarks.md) (the page part,
  not the internal notes).
- **Sections:** hero (with the motto and a looping screenshot or a
  static image of a Landmark), what a Landmark is, how claiming works,
  what it costs (the tiers from business-landmarks.md, marked "planned"),
  FAQ, and a footer link back to the game ("Explore the world").
- **Register / sign in:** a "Claim your place" primary button and a
  "Sign in" link. Both use the same magic-link accounts as the game
  (`POST /auth/magic-link`), with `next=/business/`, so one identity
  works in both places. After sign-in the page shows "Signed in as
  <name>. The business portal opens soon; we will email you when your
  city is ready," and a "Try the game" button.
  - If the API's magic-link endpoint does not support `next`, add it
    (an allowlisted relative path only; never an absolute URL, to avoid
    an open redirect).
  - The business portal itself is **to be defined** (a later task). It
    will live at `business.terrastead.world`; this page is its front
    door.
- **SEO and sharing:** `<title>`, meta description, Open Graph and
  Twitter tags, and `hreflang` alternates per locale (`?lang=`).

### 3. IP location (`GET /geo`)

- **Data:** DB-IP "IP to City Lite" (CC BY 4.0, monthly mmdb, no
  account or API key). A `geoip` init job downloads it into a volume
  once a month; the API opens it read-only (`maxminddb` crate) and
  reloads it when the file changes. The page credits DB-IP in the
  footer, as the licence requires. No external call at request time.
- **Endpoint:** `GET /geo` → `{ "lon": 19.04, "lat": 47.50, "city":
  "Budapest", "country": "HU", "source": "ip" }`, rounded to 2 decimals
  (about 1 km). With no database or no match: the featured city from
  config (`features.yaml` → `featured_city`, default Budapest) with
  `"source": "featured"`. `Cache-Control: private, max-age=3600`. The IP
  comes from `X-Real-IP`, trusted only from the edge (same rule as the
  admin service's trusted proxies). The IP is not logged or stored.
- **Client:** the first camera position comes from `/geo` unless a deep
  link sets it. The existing "Find me" button keeps its behaviour.

### 4. Edge

- `location /business/` serves `web/business/`, with the same cache rules
  as `/`. In production, `business.terrastead.world` serves the same
  files at `/`.

## Tests and acceptance

- **Unit:** the skip rules (signed in, stored choice, each deep link,
  `?gate=1`), as a pure function `shouldShowGate({me, stored, url})`.
- **API:** `/geo` with a fixture mmdb returns the city; with no
  database returns the featured city; a private IP returns featured.
- `node tools/i18n-check.mjs` exits 0.
- **Manual:**
  - a fresh browser shows the dimmed, orbiting map at the IP city with
    the two buttons; "I'm a player" fades into spectator mode; a reload
    goes straight to the game;
  - "I'm a business" opens the business page, in the current language;
    "Claim your place" sends a magic link, and following it from Mailpit
    returns to the business page signed in;
  - a signed-in player never sees the gate;
  - `?plot=<id>` opens directly on the plot.

## Notes for later (not in this task)

- Measure the gate's choices (player, business, sign-in, bounce) as a
  privacy-friendly counter with no identifiers, for the conversion
  funnel in Grafana.
- The business portal: claiming, verification, the Landmark editor and
  billing.
