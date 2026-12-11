# 19 — Client: API, realtime, store, spectator mode, onboarding, HUD and panel host

**Wave:** 3. It can start right after the wave 1 contracts. Mock the API
until T11 lands.
**Depends on:** the contracts. T11 and T17 are needed for end-to-end
checks.

**Owns:**
- `web/js/net/**` (`api.js`, `rt.js`, `messages.js`);
- `web/js/game/{store,hud,state,onboarding,panels-registry,plotcard,messages}.js`
  (`state.js` is deleted or reduced to a re-export shim);
- `web/index.html`, `web/css/app.css`, `web/hud-demo.html`.

## Goal

Replace the `localStorage` game mock with the real server, and make the
first minute great:
- a visitor lands on the live map as a **spectator**, with every game
  control visible but greyed out and only **Register** active;
- signs in with an email link;
- goes through a 4-step **onboarding**: name, profession, hobbies, home;
- arrives as a player with a working HUD.

This task also hosts the panels that T21 fills.

## Read first

- [contracts/client.md](../../../reference/contracts/client.md): your exports are fixed
  there;
- [contracts/api.md](../../../reference/contracts/api.md);
- the "Spectator mode", "First session", "Housing" and "Languages"
  sections of [docs/explanation/game-design.md](../../../explanation/game-design.md);
- the current `web/js/game/hud.js`, `state.js` and `icons.js`, and
  `web/index.html`: keep the look, replace the mock logic.

## Spec

1. **`net/api.js` and `net/rt.js`** as in client.md.
   - Errors become `ApiError`s; messages are shown through
     `t(err.key, err.params)`.
   - `rt` reconnects with exponential backoff (1 s up to 30 s). On
     reconnect, call `/notifications?since=<last seen>` and replay the
     results as `notify` events.
2. **`game/store.js`.**
   - **On load:** `api.me()`.
     - `401` means spectator mode.
     - `onboarded:false` opens onboarding.
     - Otherwise it's a player.
   - `config` comes from `/config/public`, loaded once.
   - **`rt` events:**
     - `state` → merge into `me` (wallet, avatar);
     - `notify` → a toast plus a badge on the inbox panel;
     - `hazard` → a world toast.
3. **Spectator mode** (`hud.js`).
   - The full HUD renders, but the coins, owned and level badges show
     "—", the toolbar buttons are disabled, and every panel button is
     greyed out.
   - A prominent **Register / Sign in** button opens a small modal:
     email field, plus a language picker (the current locale is
     preselected), then `api.magicLink`, then "Check your inbox". In dev,
     show a link to Mailpit.
   - **The plot card works read-only:** owner, value and status are
     shown, and the action buttons say "Sign in to buy".
   - **The search box** (a new HUD element, top centre) works for
     everyone: `api.search` with debounced autocomplete, flying to the
     chosen result via `onFlyTo`.
4. **Onboarding** (`onboarding.js`): a full-screen, game-style wizard
   over the live map, using `api` calls only.
   1. **Name:** the name builder (pick an adjective and a noun from
      `/names`, with a shuffle button). There is **no free text**.
   2. **Profession:** cards from `/professions?city_id=`, showing the
      local wage hint.
   3. **Hobbies:** pick up to 3.
   4. **Home:** three big choices.
      - **Park bench (homeless):** "free, no tax, slower recovery".
      - **Rent:** an embedded list from `/rentals/search` around the
        view, cheapest 10.
      - **Buy:** the cheapest 5 NPC plots nearby, through
        `/rentals/search` items marked buyable. If that isn't feasible,
        show "Buy later from the map" and fall back to homeless; note it
        in your report.
   - **Submit** `api.onboarding({... , lon, lat})`. Then a short
     celebration, and fly to the avatar's position.
5. **HUD wiring** (`hud.js`), keeping the current visual style.
   - **Top bar:** level/seniority badge, display name, coins (wallet
     balance, formatted per locale), plots owned, city name, a **game
     clock** in the city's local time (from `/world/city`), and the
     weather pill.
   - **Toolbar:** built from the panel registry. Keys 1–9 map to the
     panels' hotkeys.
   - **Inbox badge**, and a "**Find me**" button that flies to the
     avatar's position.
   - **Away summary modal:** if `me.away_summary` is set, show it on
     load with two buttons, "Carry on" and "Fresh start" →
     `api.returnChoice`.
6. **Plot card** (`plotcard.js`, used by `hud.showPlot`). It shows the
   `Plot` JSON from the API:
   - title (business name, address or kind), kind and category chips;
   - area, height, **slope with a buildable badge**;
   - status, owner and value.
   - **Context actions**, by state, each calling `api` and refreshing the
     card from the response:

     | State | Actions |
     |---|---|
     | NPC | **Buy** (with a mortgage toggle showing the down payment and daily payment from `quote`), **Rent here** (if vacant) |
     | Mine | **List for sale**, **Sell back** (showing the price), **List for rent**, **Open business** (opens T21's business panel via `openPanel("business", {plotId})`), **Upgrade**, **Insurance** |
     | Listed | **Buy** |
     | Auction open | **Bid** (min, +1%, +10%), with the countdown |
     | Bankrupt | A "Broken — for sale cheap" banner with **Bid** |
     | Civic | "Public building", plus "Workplace for …" |

   - **Errors** show inline, translated.
7. **Panel host** (`panels-registry.js`):
   - the registry and the toolbar rendering;
   - a right-side drawer container on desktop, a bottom sheet on mobile;
   - `openPanel`;
   - `index.html` imports `web/js/game/panels/index.js` (T21). Until T21
     lands, create that file only if it is missing, exporting nothing,
     and note it.
8. **`index.html` and `app.css`:**
   - add the search box, the modals, the drawer, and `<link
     rel=stylesheet href="/css/panels.css">` (T21 creates the file);
   - remove the old mock-only markup.
   - `hud-demo.html` keeps working with a **mock `api`** (`net/mock.js`,
     owned by you), so the HUD can be reviewed without the backend.
9. **All new strings** go through `t()`, with en and hu in
   `game/messages.js` and `net/messages.js`.

## Acceptance

- **Fresh browser:**
  1. the map loads as a spectator, the controls are greyed out, and
     search works;
  2. register: the email arrives in Mailpit, and the link logs in;
  3. onboarding, homeless and then renter in a second account, completes
     in under 60 seconds;
  4. the HUD shows a real balance that changes when the tick pays wages
     (with an accelerated tick).
- **The plot card:** buy an NPC building, then list it for rent, then
  sell it back. Each action updates the balance live through `rt`.
- An `outbid` notification from another account shows a toast.
- At 390×844 (phone width) everything is usable: a bottom sheet, a
  scrollable toolbar.
- There are no console errors, and the network panel shows no `/api`
  calls from modules other than `api.js`.

## Review amendments (binding; they override anything above)

- **Onboarding "Buy"** uses `GET /market/buyable?bbox=` (T12); keep the
  homeless fallback while it returns 501.
- **Store** also holds `view: {bbox, zoom, center}` (`main.js` updates it
  on view change) and `openPanels: Set<string>`, which `panels-registry`
  updates. Rentals and other panels read the viewport from `store`.
- **The panel `ctx`** includes `selectPlotId(id)`: it calls the
  callback `main.js` registered through `hud.onSelectPlotId`.
- **`hud`** also exports `hud.selectPlotId(id)`, which forwards to the
  same callback, for layers.
