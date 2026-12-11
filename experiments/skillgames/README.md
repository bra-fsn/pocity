# Skill games hall (experiment)

A standalone prototype of **skill-decided** minigames that can charge a coin entry fee, built
instead of a casino. It is not part of the game workspace, has no database, and uses a fake
wallet (1,000 coins) per browser session cookie.

## Run

```sh
cd experiments/skillgames
cargo run                      # add --ignore-rust-version if your toolchain is older
# open http://127.0.0.1:8095/
```

Environment knobs (all optional): `SG_ADDR` (default `127.0.0.1:8095`), `SG_WINDOW_SECS`
(tournament window, default 180), `SG_CUT_BP` (house cut in basis points, default 1000),
`SG_MIN_PLAYERS` (default 3), `SG_DAILY_LOSS_CAP` (coins, default 300).

Checks: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`.

To try a tournament alone: use **+ player** (debug: a new wallet and cookie) and the player
drop-down in the header to switch between wallets. Enter the same tournament with three
players, play, and wait for the window plus the game time limit (about 2 minutes with
`SG_WINDOW_SECS=15` for the 90 s games). The page polls every 2 s.

## The games (30-90 s, scored 0-1000 by the server)

| Game | Skill | Score |
|---|---|---|
| **Delivery Dash** (90 s) | Route puzzle: 7 deliveries on a seeded 8x8 street grid with buildings. Order your stops. | `1000 * optimum / your_length`. The optimum is a Held-Karp exact tour computed on the server. |
| **Fair Price** (90 s) | City knowledge: 5 questions, such as the monthly rent of a 60 m2 flat in a district, or a typical July high. | Closeness: within x2 (rents) or 8 degrees (weather) scores partially; exact scores full. |
| **Steady Hand** (30 s) | Precision: stop a moving needle on a target, 5 rounds, faster each round. | Per round, `1 - error/0.25` of 200. |

Data for Fair Price: rents use the real `config/economy.yaml` formulas
(`plot_value_per_m2_expr`, `rent_yield_per_year`, `unit_area_m2`) over a small fixture of city
inputs (a unit test pins Budapest to about 1,000 coins/month). Temperatures come from a fixed
climatology fixture; the live GFS weather bake is a forecast and not reachable without the full
stack. Every seed applies a "market of the day" jitter (+-8 % rent, +-1 degree), so memorising
the fixture does not win. A real integration would read the reality service and `config/` through
`terra-core` instead of the embedded fixture.

## Formats

- **Practice**: free, no coins, results explained immediately.
- **Tournament**: one open tournament per game and fee tier (20 and 100 coins). Everyone plays
  the same seed. One entry per player. After the window closes and the last started attempt has
  expired, the pool minus the house cut pays the top three (50/30/20, renormalised if fewer
  scored). Fewer than 3 entrants, or nobody scored: all fees refunded, no cut.
- **Duel**: asynchronous; both sides play the same seed. Winner takes the pot minus the cut; a tie
  splits it; an unaccepted duel refunds after 10 min; a no-show forfeits after 10 min.

## Fairness and anti-cheat

- **Commit and reveal.** The server draws a 32-byte seed from `/dev/urandom` and publishes
  `commit = SHA-256("sg-commit-v1:" || seed)` when the tournament, duel or attempt exists. The
  seed is revealed only after settlement. The page has a Verify button that re-hashes the revealed
  seed with WebCrypto. The puzzle is a pure function of `(seed, game)`, so the same seed always
  gives the same puzzle (unit-tested).
- **Server-authoritative.** The client sends a route, guesses or press timestamps, never a score.
  Price truths are never serialised to the client (tested). Tournament and duel results show only
  the points until settlement, so players cannot leak answers.
- **Idempotency and replay.** Every entry, accept and submission carries an idempotency key.
  The same key returns the same result without a second charge; a different key on an already
  submitted attempt or already joined tournament is refused. The ledger refuses a reused key with
  different parameters.
- **Timing plausibility.** Press times must lie inside their round, at least 150 ms after it
  starts; four or more presses within 2 ms of perfect are rejected as machine-precise; claimed
  times cannot exceed the server-observed elapsed time. Implausible input burns the attempt.
  Submissions faster than a minimum think time, or after the deadline, are rejected.
- **Limits.** Stake cap per entry (100 coins), minimum stake, daily net-loss cap (300 coins per
  UTC day, net of prizes and refunds), per-player rate limit (90 requests per minute), max 3 open
  duels per player.
- **Collusion guard.** The same two accounts may complete only one duel per 24 h, and you cannot
  accept your own duel. Losing on purpose to an alt can therefore move at most one stake cap per
  pair per day, and the daily loss cap bounds the loser. This limits, but does not remove, the
  coin-transfer risk the research flags.
- **Age gating** is not implemented. It is an integration requirement: a verified age and region
  gate before the hall opens, and no hall for minors.

### Known limits (honest)

- Dash is exactly solvable by a program in milliseconds; Steady Hand can be played by an
  auto-clicker with injected jitter; Fair Price answers can be looked up. The checks above raise
  the cost but cannot stop a determined script. Tournament puzzles are the same for everyone, so
  a solved route can be shared with friends who have not played yet. Mitigations if this goes
  forward: per-player variants of the same difficulty, behavioural telemetry, a cap on prize value,
  and cosmetic-only prizes.
- The collusion guard counts pairs, not rings of accounts.
- In-memory state: a restart loses everything.

## Economics

Coins are integer centi-coins (`i64`), as in the main game. The ledger is double-entry with a
`Faucet` (the starting grant only), a `Sink` and per-contest `Escrow` accounts; every posting moves
coins between accounts, so the sum of all balances is always zero (tested, and shown as
`ledger_checksum`).

- **Sink:** the house cut (default 10 % of each pool, configurable) plus integer rounding
  remainders are posted to `Sink` and destroyed. Nothing is kept by a "house" balance, so the
  game never accumulates coins it could pay back out.
- **No coin is created:** tests assert `prizes + cut + rounding == pool` for many pool and cut
  values, that escrow ends at zero, and that circulating coins fall by exactly the sink amount.
- **Example:** 3 players pay 100 coins each. Pool 300, cut 30 destroyed, 270 paid as 135/81/54.
  Average expected loss per entry for an average-skill player is the cut (10 %); better players
  win coins from weaker ones, so this moves coins between players as well as destroying them.
- **Sizing:** with a 300-coin daily loss cap and a 10 % cut, one player can destroy at most
  about 30 coins a day through the hall if they lose the whole cap; a typical player destroys
  single-digit coins. For comparison the economy config's starter grant is 1,200 coins and a
  month of food plus rent is about 1,150, so the hall is a small sink, not a main one. A higher
  cut (15-20 %) is possible, but the less fair it feels the less it is used; tune with the
  simulator.

## Why skill, not chance

`docs/explanation/research/2026-12-engagement-and-arc.md` section 4 concludes: no chance-based
coin staking (ratings, app stores, gray-market transfer risk, ethics), and PvP wagering is
a hard no because losing on purpose is a free coin transfer to an alt. Section 6.2 rule 5 says
"no chance-for-value anywhere". This prototype therefore has: no random outcome after the puzzle is
fixed (the seed only generates the puzzle, and every player gets the same one), no
variable-ratio rewards, no near-miss animations, no autoplay, no "double or nothing", no
leaderboard of biggest wins. Section 4.4 lists skill minigames and the forecast league as the
recommended alternative.

Open risks that the research would still flag, and that need counsel before integration:
(1) coins are a transferable store of value (the UK Gambling Commission view in section 4.1),
and an entry fee plus a prize pool is consideration plus prize even when the outcome is skill;
(2) **duels with stakes are exactly the PvP coin movement the research rejects**. The pair
limit and caps only bound it. The duel format is included because it was requested; the safer
launch is tournaments only, or duels with the stake removed (bragging rights, cosmetic prize).
Skill-contest law differs per country, and several treat paid skill contests with prizes
separately from gambling.

## What integration would take

- **Ledger:** replace `ledger.rs` with `terra-db` postings: `Player -> Escrow(contest)` on entry,
  `Escrow -> Player` for prizes and refunds, `Escrow -> Sink` for the cut. Keep the idempotency key
  as the ledger posting key (`t{id}:fee:{player}`, `t{id}:prize:{rank}`), which is already how
  this prototype keys them, so a retried settlement cannot double-pay. Settlement should be one DB
  transaction per contest.
- **Contracts:** new contract entries for tables (`skill_contests`, `skill_entries`), endpoints,
  error keys (`insufficient_funds`, `daily_loss_cap`, ...) and ledger reasons; error keys are
  already keys, not prose.
- **Tick:** `Engine::tick` becomes a stage in `terra-tick` (open, close, settle, expire); timing
  windows use the tick clock; contests survive restarts.
- **Config:** cut, fees, caps, payout weights, window lengths and limits move to `config/` as a
  new YAML file with a JSON Schema. Fair Price reads rents from `terra-core`'s economy functions and
  weather from the reality service.
- **Client:** i18n keys (all strings here are English), a panel under `web/js/game/panels/`,
  the real session instead of the cookie.
- **Safety and compliance:** age and region gate, self-exclusion and cool-down after the loss
  cap, session time display, a published economy report of the sink (pillar 5), rate limits at
  the edge, anomaly detection for collusion (pair and ring graphs), counsel sign-off.
- **Plans:** it would be a new plan in `docs/plans/` after the economy and tick plans (09, 15)
  and ledger (10), with this folder as the reference.
