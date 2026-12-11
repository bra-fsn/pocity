# Ideas backlog

Ideas that are not plans yet. Each one says why it fits, what can go
wrong, and how to keep it safe. When an idea is accepted, it becomes a
plan in [plans/v1/wip/](../plans/v1/wip/).

The rule that shapes all of them: **anything the real world can prove
cheaply gives cosmetics, social status or discovery, never coins or
power.** That makes cheating pointless instead of trying to make it
impossible.

## Walk mode: your avatar follows your phone

**Idea:** the player turns on location sync for a walk. Their avatar
walks the same streets in the game, and real presence unlocks things.
It fits pillar 1, "your real street, playable".

**Three modes:**
- **Check-in:** one tap ("I'm here") stamps the place. This is the
  default; it costs no battery and shares one point.
- **Walk session:** on demand, while the page is open, for at most 2
  hours. It ends on its own.
- **Permanent background tracking:** not offered. A web app can't do
  it reliably (iOS stops background location for web pages), and it is
  the riskiest for privacy.

**Problems and answers:**

| Problem | Answer |
|---|---|
| GPS is trivial to fake (spoofing apps, devtools) | Rewards are stamps, badges, fog-of-war discovery and diary entries, never coins. Plausibility checks (speed, teleports, consistency with the IP's country) only decide whether a stamp counts. A web page can't attest the device; a native app could later (Play Integrity, App Attest). |
| Stalking and safety: a live position is sensitive personal data | Other players **never** see a synced position live. The public avatar position is delayed by hours and snapped to the district. Home and work are never shown. Sync is opt-in per session, with a visible indicator. |
| Data protection | The phone reduces the position to a coarse cell (about 150 m) before sending. The server keeps only the stamp (place, day), not the track. This goes in the privacy policy (plan 30). |
| Walking into traffic, trespassing (Pokémon GO lawsuits) | Stamps sit only on public OSM places (parks, squares, monuments, shops' street fronts), never on private property, schools or roads. Show a "watch where you walk" notice; give no rewards above walking speed. |
| Rural players and people who can't walk far are disadvantaged | Only cosmetics depend on walking. Every economic action stays doable from the couch. |

## Treasure hunts (virtual geocaching)

- **Landmark hunts (B2B):** a Landmark business hides a "treasure" at
  its place. Players who find it on the map, or stamp it in walk mode,
  get a cosmetic and the business's offer code. Pay-per-redemption
  pricing fits this (plan 33).
- **Map riddles, no walking needed:** a clue such as "the bakery
  across from the church with a green roof, in Szeged" is solved by
  exploring the 3D map. There is a daily world riddle, and solving it
  gives a shareable "solved in 4 minutes" card (plan 32). This
  "GeoGuessr inside our own world" loop costs nothing to run.
- **Player-made hunts:** a chain of 3–7 public places built from
  templates (no free text). They are reviewed by votes and reports, and
  they can only use public OSM places, which avoids the classic
  geocaching problems on private property.
- **City hunts:** a council can publish a hunt as a city event (a
  tourism-board sponsorship later).

## Team play

- **Households:** 2–4 players share a home and split the rent; one
  diary for the flat.
- **Partnerships:** a business with up to 3 owners and fixed shares of
  the profit, written in the ledger.
- **City projects (also a coin sink):** the council proposes a public
  work (a park, a tram stop, a festival). Players contribute coins or
  work hours, and when it's complete the city gets a lasting boost
  (demand, mood, visitors) and the contributors' names go on a plaque.
  This turns the council from levers into shared goals.
- **Street teams:** players on the same street compete in a weekly
  league (best-kept street, busiest street at night, most visitors).
- **Twin cities and rivalries:** city-vs-city weekly metrics, matched by
  size.
- **Disaster response:** when a real hazard hits a city (a flood, a
  quake), players volunteer hours to repair buildings, and get
  recognition and a share of the insurance work.

**Abuse and how to contain it:**

| Risk | Control |
|---|---|
| Harassment and offensive content | No free text anywhere: names from the name builder, messages from templates and emotes. Block and mute; reports go to the admin dashboard. |
| Alt accounts and farming (one person, many accounts) | One account per verified email or social login identity; rewards gated by account age and play days; device and IP heuristics flag clusters for review, with no automatic bans on a hunch. |
| Coin transfers between friends and real-money trading | No direct coin gifts. Value moves only through the market, inside the price band (`p2p_band`), and through capped project contributions. Circular or one-sided trades between linked accounts are flagged. |
| Vote buying and council takeovers | Residency days, one vote per account, the alt-account controls, and levers with bounded ranges. |
| Griefing (blocking a street, bidding wars to annoy) | There are no destructive actions against other players outside the economic rules. Bids lock escrow, so they cost the griefer. |
| Team pressure (shaming members who don't pay) | Contributions are voluntary and private by default; only totals are shown. |

## Making the world feel alive

- **Real timetables:** trams, buses and trains move along real routes
  from GTFS timetables. The data is free and can be precomputed, which
  fits local-first. Real-time feeds are optional per city.
- **Local legends:** when an avatar visits a notable place, a short
  fact from Wikidata or Wikipedia appears ("built in 1896"). It comes
  from a local dump, with no API calls.
- **Seasons and holidays:** real holidays in each country decorate
  streets and change demand (Christmas markets, Ramadan evenings,
  Golden Week travel).
- **Real records:** the world's highest café, the busiest street,
  the first Landmark on each continent: small public leaderboards that
  make good share cards.
