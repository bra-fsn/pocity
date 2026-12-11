# 21 — Client panels: avatar, bond, business, rentals, wallet, civic, inbox

**Wave:** 4.
**Depends on:** T19 (the panel host and `api`). The backend comes from
T12–T14; use T19's mock API until those land.
**Owns:** `web/js/game/panels/**` and `web/css/panels.css`. Export the
procedural face as `web/js/game/panels/face.js` (`renderFace(seed, mood)`,
returning an SVG string), because T22 reuses it on the map.

## Goal

The screens where players care for their avatar, run their business,
find a home, manage their money and take part in their city. Each panel
is registered with T19's panel registry, and uses only `ctx.api`,
`ctx.store`, `ctx.rt` and the other `ctx` helpers.

## Read first

- [contracts/client.md](../../../reference/contracts/client.md): the panel registry and
  `ctx`;
- [contracts/api.md](../../../reference/contracts/api.md);
- the "The bond", "Running a business", "Housing", "Banks", "Politics"
  and "Safety by design" sections of
  [docs/explanation/game-design.md](../../../explanation/game-design.md);
- the current HUD look in `web/css/app.css`. Match it: chunky rounded
  cards, Fredoka, key-hint chips.

## Panels

All of these are registered from `panels/index.js`. Each lives in its own
file and has its own `messages.js` entries (en and hu).

| Panel (id, hotkey) | Content and behaviour |
|---|---|
| `avatar` (4) | **A big portrait card.** A **procedural SVG face**, built from shapes and parametrised by a seed from the account ID: skin, hair and clothes from fixed palettes, with no uploads. The face's **expression follows `mood`**: happy, content, hungry, tired, bored, grumpy. **Needs bars:** food, rest and fun. **Current activity:** "At work at Café X until 17:00", or "Travelling to Pilisvörösvár by train, arrives 14:20". Profession and seniority, with progress to the next level. Hobbies (editable, max 3) and the daily budget slider. **Buttons:** "Find me", Travel (a city picker using search, then the quote list, then confirm), Training (a profession picker with fee and duration) |
| `today` (5) | **Two daily choices** as big tappable cards: "Lunch: pick one of 3" in the morning slot, "Tonight: pick one of 3" in the evening slot. Each card shows the place's name, category icon and distance, plus a familiarity badge (new, known, regular or favourite). After choosing, show the chosen card and a small trait nudge animation ("+foodie"). If the slot has passed, show what the avatar did instead |
| `diary` (6) | The last 7 days as postcards. **Render text from facts with localised templates**, e.g. `diary.visit.favourite`: "{place} again — they know my order now." Use several template variants per fact kind, picked by a hash of `(day, seq)`, so the entries feel varied but stay stable. Weather icon per day. **Share:** render a postcard PNG on a canvas (text, weather icon, a small map crop, the avatar face) and download it, or use the Web Share API |
| `places` | Tabs: **My places** (familiarity list, which flies to a place on tap); **Passport** (a sticker grid for the current city, greyed until stamped, with the completion reward); **Friends** (the list, with levels) |
| `business` (7) | **No business:** a picker shows the owned plots that are eligible, then a category (allowed by zoning), then a **name builder** (adjective + noun + the category word, with a shuffle button), then confirm. **Has a business:** **the one-screen model**: three segmented controls (price level, opening hours, staff stepper with the cap), today's profit (big number), a 30-day revenue/cost chart (inline SVG, no library), the hint card, a regulars count, and Close business |
| `rentals` (8) | **Search mode:** a list synced to the map viewport (the clusters and pins themselves are T22's map layer; this panel shows the list and filters: max rent, min area, near work). Tapping an item selects the plot on the map (`ctx.selectPlotId`). **Landlord mode:** my listings and their status (vacant, NPC tenant, player tenant) |
| `wallet` (9) | Balance, escrow and deposit; deposit/withdraw. **Holdings:** each with value, condition, damage, insurance toggle, tax arrears warning, and Upgrade (condition, style picker from `config.economy.styles`, add floor) with costs. **Mortgages:** balance, daily payment, missed days |
| `civic` | The city page: rules (taxes, zoning summary, budget split as a donut in SVG), council members, NPC council banner. **Proposals:** list, vote; council members get "Propose" with a lever picker and a bounded slider or checkboxes, never free text. **Election:** phase timeline, candidacy button, ballot. Spectators can view, but not act |
| `inbox` | Notifications, newest first, rendered from `kind` + `payload` through templates. Tap to act: outbid opens the plot card with a Bid button, `tenant_found` opens the rentals panel, and so on. Mark-all-read |

## Shared rules

- **No free text input anywhere**, except the numeric fields: amounts,
  and sliders with bounds. Names only come from builders.
- All amounts are formatted with `Intl.NumberFormat` in the current
  locale, as coins.
- **Optimistic UI only for local toggles.** Money actions wait for the
  server response, show a spinner on the button, and then refresh from
  the response.
- Panels are accessible: buttons are real `<button>`s, there are focus
  styles, and the panel traps focus while open as a sheet.
- **Mobile:** every panel works as a bottom sheet at 390 px width.

## Acceptance

Against the full stack, with an accelerated tick:
- The avatar's face changes expression as its needs drop. The lunch
  choice made at 08:00 appears in the diary text that evening.
- Open "Sunny Bear Café" from the business panel. Changing staff and
  price shows up in the next hours' profit chart.
- Rent a flat from the rentals panel list. A tenant appears on the
  owned flat in landlord mode.
- The civic panel shows Budapest's NPC council and its default taxes. In
  a test city with a player council, a proposal can be made and voted
  on.
- Every panel looks right at 1280×800 and 390×844. Screenshots are
  attached to the report.

## Review amendments (binding; they override anything above)

- **Depends** also on T12–T14 for the endpoints `GET /holdings`,
  `GET /rentals/mine`, `GET /bank/mortgages`, the choice `familiarity`,
  `fire` and `quit`; until they land, use the mock API.
- **The rentals panel** reads the viewport from `store.get().view`, and
  subscribes to it.
- **The choice cards** show the `familiarity` from the API.
