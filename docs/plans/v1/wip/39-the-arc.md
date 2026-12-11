# 39 — The arc: agenda, chapters, achievements and shared goals

**Depends on:** 13 and 16 (avatar, routine, diary, tick), 14 (civic),
18 (snapshots), 21 (panels), 32 (sharing and challenges), 38 (flats).
**Owns:**
- `crates/core/src/progress/**` (new): chapters, achievements, agenda
  and leagues as pure functions over game events;
- `config/progress.yaml` (new);
- a migration for `game.progress`, `game.achievements`, `game.agenda`,
  `game.city_projects` and `game.league_*`;
- `crates/tick/src/stages/progress.rs`;
- `crates/api/src/routes/progress.rs`;
- `web/js/game/panels/{agenda,chapters,passport,league,projects}.js`.

**Research and rationale:**
[2026-12-engagement-and-arc.md](../../../explanation/research/2026-12-engagement-and-arc.md).
Its "engaging, not exploitative" rules (§6.2) are binding for this
plan.

## Goal

Give the sandbox a spine. A player always knows (a) what to decide today,
(b) where they are heading this month, and (c) what they are building
with other people, and every step opens a new part of the game. Nothing
here is bought, nothing is lost by missing a day, and the day really
ends.

## Spec

### 1. Daily agenda (the habit core, "do now" #1)
- Each local morning the tick prepares **2–5 pending decisions** from the
  player's real situation, not chores. Examples:
  - pick today's lunch place (the routine choice that already exists);
  - a tenant asks for a repair: fix it, or let the condition drop;
  - a bid was outbid;
  - rent is due tomorrow and the wallet is short;
  - a council vote is open;
  - a friend's challenge;
  - a city project needs 3 more contributors.
- Each decision has a sensible **default** the avatar takes at the end
  of the day if the player doesn't answer. Missing a day costs nothing
  beyond that default.
- **End-of-day tally:** the diary's last entry summarises the day
  (earned, spent, decisions, a highlight). Then "Done for today": no
  infinite feed.
- Generators are pure functions in `progress::agenda` over the player's
  state. Each one is listed and tuned in `config/progress.yaml`.

### 2. Life chapters (the ladder, "do now" #2)
- Chapters 0–9 as in the research ladder: first 60 seconds, settling in,
  getting by, making a living, homeowner, entrepreneur, neighbour, civic
  figure, mayor/magnate, legacy.
- Each chapter has 3–5 goals with **branches**: employee, landlord,
  entrepreneur or politician routes all count.
- Completing a chapter **unlocks a system**, not just a badge. Examples:
  the street league after chapter 2, landlord tools after chapter 4,
  council candidacy after chapter 6. Systems that exist today stay open
  to everyone; gating applies only to new features, so that no current
  player loses anything.
- A chapter card shows in the HUD. Goals are evaluated from events
  (ledger postings, holdings, diary, civic), never from client claims.
- **Pioneer route:** a player alone in their village or district gets a
  pioneer chapter (village founder title, a mini-council they chair, a
  plaque), so low density becomes a feature.

### 3. Achievements, passport and collections ("do now" #13)
- **Achievements:** deterministic and from server events; about 60 at
  launch. Examples: "first rent paid", "10 regulars", "survived a flood",
  "visited 5 districts". They are never random and never paid.
- **Passport:** a stamp per district, city and landmark the avatar has
  visited. It doubles as a map of your life.
- **Collections:** street albums (every business category on your
  street), a "regulars" book, and real-weather events experienced.

### 4. City projects (shared goals at low density, "do now" #3)
- A city (NPC council or players) proposes a project from a catalogue:
  a park upgrade, a tram stop, a festival, a flood wall. It has a coin
  target, a deadline and a visible effect on the map and in the economy,
  for example more demand or a lower hazard.
- **Contributions:**
  - coins (capped per player per day, posted to a project account, a
    natural coin sink);
  - work shifts (the avatar volunteers instead of working, so time is the
    cost);
  - help requests filled.
- **Completion:** a plaque lists the contributors, a diary entry is
  written, and the effect switches on. A failed project refunds the
  coins. Everything goes through the ledger, with idempotent keys.
- NPCs contribute a baseline, so lone players can still finish small
  projects.

### 5. Weekly leagues ("do now / experiment" #5)
- Brackets of 20–30 players, by activity level (not wealth), in the
  player's region. Scores are a weekly composite (wages earned, decisions
  made, projects contributed, visitors to your business), capped so
  money can't buy rank.
- Rewards are cosmetic only. The tables reset weekly; nothing else
  resets.
- Under-16 accounts: leagues without names (§6.2 rule 8).

### 6. Daily world riddle and forecast league ("do now" #4)
- **Riddle:** each day, one real place (a street view of our map from a
  seeded camera) to guess. It's the same for everyone and shareable
  (plan 32), with no coins involved.
- **Forecast league:** predict tomorrow's high temperature or rain in your
  city from our own GFS data, scored the next day against the baked
  observation. It is skill, free and weekly. This is the safe substitute
  for betting.

### 7. Seasons (later, after 1–4)
3-month cosmetic seasons with a spotlight city, a free track (and the
plan 33 supporter track), and returning archive cosmetics. Property,
coins and titles never reset.

### 8. Guardrails (from research §6.2, enforced in code and config)
- No streak can cost coins. Streaks ("days lived") are optional and can
  be switched off, and protection is earned, never bought.
- Notifications are opt-in, at most 1 a day, never at local night, and
  never guilt-tripping.
- A break prompt appears after 90 minutes of play; "play time today" is
  shown in settings.
- No feature may offer a chance-for-value or a coin stake.
- Metrics: D1, D7 and D30 alongside sessions per day and late-night play
  share; a feature that raises only compulsive use is capped.

## Tests
- **Unit:** each agenda generator (inputs → decisions and defaults),
  chapter goal evaluation for each branch, achievement triggers, league
  bracketing and score caps, project accounting (contribute, complete,
  refund) with ledger balances, and the riddle and forecast scoring.
- **Integration:** a sim scenario (plan 23) runs 50 bots for 30 game days
  and checks that chapter completions are spread out (no chapter
  completed by more than 90 % on day 1, none unreachable), that projects
  complete in cities with players, and that the coin supply stays within
  the drift limit with projects as a sink.

## Acceptance
- A new player in Budapest sees a 3-decision agenda on day 1, finishes
  chapter 1 by day 3 without trying hard, and gets the end-of-day tally
  each day.
- A lone player in a village gets the pioneer chapter and can finish a
  small project with NPC help.
- Two players contribute to one project; on completion both see the
  plaque and the map effect.
- None of the guardrails in §8 is violated (checked by tests where
  possible, and by review).
