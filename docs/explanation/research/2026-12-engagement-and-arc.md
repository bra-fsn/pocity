# Terrastead: engagement, the long arc, human layers, casino and driving

*Research note, 2026-12-11. Builds on
[2026-12-monetization-social.md](2026-12-monetization-social.md) (do not
repeat it) and on [game-design.md](../game-design.md),
[ideas-backlog.md](../ideas-backlog.md), plan 32 (sharing) and plan 37
(living city). Citations are numbered `[n]` and listed at the end, with
access date 2026-12-11. This is not legal advice; every legal point
marked **(verify)** needs a lawyer before launch.*

## 0. Summary

- **The diagnosis.** Terrastead has a good world and a good bond (the
  avatar, the diary) but no *chapters* and no *appointments*. Pillar 3
  ("the world runs while you're away") is right, but it means the player
  needs a reason to *decide* something, not a reason to *grind*. The fix
  is a small daily agenda of real decisions, a visible ladder of life
  chapters, and a few shared rhythms (daily riddle, weekly street league,
  monthly spotlight city).
- **Casino: no.** Coin-staked chance games ("slots", roulette, dice) would
  force an 18+/R18+ rating on the whole product, endanger app-store
  listing, and invite the exact gray-market that the game's one hard rule
  (coins never touch real money) is meant to prevent. Skill games, a free
  forecast league and city raffles with non-coin prizes give 80% of the
  fun at ~0 legal cost (section 4).
- **Driving: a ride-along camera, yes; a free-roam driveable car, not yet.**
  Own cars as garage objects with a fuel cost line, and add a street-level
  chase camera on the avatar's existing trip (plan 37). A physics car on
  our data is feasible but is a large asset and LOD burden (section 5).
- **Engagement without exploitation** is also the cheaper regulatory path:
  our coins cannot be bought, which keeps us outside most of the EU
  in-game-currency work. Keep it that way (section 6).

## 1. Retention and core-loop mechanics: what works and why

Evidence quality varies; I flag it. Company-reported numbers are marked
*(reported)*. I found **no** published, independent figure for "guild
members have X% higher D30"; the strongest items are A/B tests (Duolingo)
and design post-mortems. Social-feature gaps are also confounded by
selection (engaged players join guilds) [26].

The three self-determination-theory needs (autonomy, competence,
relatedness) each independently predicted enjoyment and future play in
the classic study of video games [24]. They are the useful lens below:
they explain the pull, though not problematic use [24], which is why
section 6 exists.

| Game | Concrete mechanic | Driver | What Terrastead can take |
|---|---|---|---|
| **Duolingo** | Streak, with freezes; daily goal split from streak (one lesson extends it); leagues (weekly brackets, promote/relegate, segmented by engagement); commit-framing at the streak prompt | Loss aversion, completion, status (leagues). A/B: separating goal and streak raised daily-streak share 19% for new learners; next-day retention 13% to 55% over a decade *(reported)* [17] | A gentle "days lived" count with earned protection, and weekly **street leagues** in small brackets. Never tie money to it. |
| **Wordle** | One puzzle per day, same for everyone, spoiler-free share grid (added after players invented it), no account [22] | Scarcity, social comparison, completion | The **daily world riddle** (plan 32): one per day, the same for everyone, shareable "solved in 4 min" card. |
| **GeoGuessr** | Real-world geography as the puzzle; daily challenge; shareable results | Competence, discovery, status | Our riddle and "find my place" challenges run on our own map, so they cost nothing. (I found no retention data for GeoGuessr itself.) |
| **Animal Crossing** | Real-time clock, daily visitors/spawns, seasonal events; routine more than goals [21] | Appointment, collection, autonomy. Developers also call it a mild FOMO mechanic [21] | We already have real time, weather, holidays. Add **appointments the world creates** (market day, council vote, a bargain listing). Keep the no-guilt rule. |
| **Stardew Valley** | Short day with a clear end-of-day tally; many parallel long goals (bundles, relationships, farm) | Competence, completion, autonomy | The **end-of-day diary + tally** is our "sleep" screen. Parallel goals (passport, regulars, properties) give "just one more" without a timer. |
| **Pokémon GO** | Location, collections, raids and Community Days that gather people on a schedule; retention was about 2x industry at launch *(reported)* [25]. Raid research shows groups coordinate both online and in person [25] | Exploration, collection, relatedness, appointment | **Spotlight city** events and the passport; walk mode stays cosmetic (backlog). |
| **Monopoly GO** | Sticker albums with trading of duplicates between friends, event calendar, friend invites. Scopely says its design makes the *social connection* matter more than skill [18] | Collection, completion, reciprocity/social obligation, variable reward | Collections (passport, regulars) yes. Sticker **packs** are variable-reward loot, which we avoid (section 4/6). Take the reciprocity (gifts of *non-coin* items), not the randomness. |
| **Clash of Clans / Hay Day** | Clans, donations of troops (giving costs the giver nothing), clan wars, neighbours' shops (Hay Day roadside shop) | Relatedness, reciprocity, status | **Companies** and **help requests** that cost the helper nothing but time. See section 3. |
| **SimCity BuildIt** | Production timers, trade with neighbours, regions | Appointment, completion | Timers exist as *work* (shift, study N days), not as pay-to-skip. |
| **EVE Online** | Fully player-driven economy and politics; CCP publishes monthly economic reports of faucets/sinks [23]; emergent stories as the product | Status, autonomy, relatedness | **Publish a monthly "world economy report"** (our pillar 5, public numbers) as content. Emergent stories come from councils, companies, rivalries. |
| **RuneScape / OSRS** | Huge parallel goals (skills, diaries), Ironman and Group Ironman, **Leagues**: time-limited seasonal modes with restricted rules, no deadline to keep rewards; design rule: never devalue old achievements [20] | Competence, status, autonomy (self-chosen constraints) | Optional **self-imposed challenge modes** (e.g. "no mortgage", "homeless start") with badges; seasons that add, never reset. |
| **Torn City** | Energy/nerve bars (pacing), factions with weekly wars, player-run economy; running since 2004 *(reported)* [19] | Pacing, relatedness, status | Our avatar needs (food/rest/fun) are the gentler bars. The lasting part is **factions**, not bars. |
| **Second Life / Habbo** | Player-made spaces and status goods; Habbo-style rooms | Autonomy, status, identity | Building looks, business signs, "my places". Their real-money trading brought regulatory and fraud problems [28], which is why our coins never touch money. |

### The mechanics, named

- **Daily loop (3 to 5 minutes).** Open the app, read the diary of the
  day, see 2 to 5 **pending decisions**, make one or two, close. The
  decisions are the habit core. Candidates: lunch and evening choice
  (already designed), a rent renewal or a tenant offer, an auction or
  bargain on a broken building, a staff request, a council vote, a
  project contribution. These are *information about the world*, so the
  variable reward is real news, not a dice roll.
- **Weekly loop.** Street league (rent earned per street, best-kept
  street), the weekly world-economy digest, a council session.
- **Monthly/seasonal loop.** Spotlight city, a cosmetic season (plan 33),
  an election cycle in cities that have players.
- **Streaks.** Use a count of "days lived" with auto-earned protection
  (one freeze per 7 days, banked up to 2). Streaks are explicitly
  targeted by the ICO and the EU Digital Fairness Act proposal (section
  6), so the feature must be switchable off and must carry no money
  penalty.
- **Session goals.** Show "today: 2 of 3 done" derived from the agenda,
  never from a timer countdown.
- **Collections.** City passport (exists), regulars (exists), a
  "street-level" album: every street name in the home district, each with
  a stamp. These are completion drivers with no randomness.
- **Prestige.** Our version is **legacy**, not reset (section 2).
- **Guild-like structures.** Companies, households, street teams, city
  councils (section 3).
- **Status goods.** Cosmetics from the fixed catalog, the plaque on a city
  project, "oldest regular", first Landmark per continent, titles.
- **Emergent economy.** NPC-as-filler already guarantees the economy never
  stalls. Players supply the stories.

## 2. The arc

### Principles

1. **Persistence over resets.** OSRS and EVE keep old achievements
   valuable [20][23]. A hard seasonal wipe would destroy owned plots,
   which is the asset the whole pitch is built on. Seasons here **add**
   (events, cosmetics, leaderboards that restart), they never wipe
   property.
2. **Chapters give the sandbox a spine.** Each chapter is 3 to 5
   goals, shown as a card. Completing it unlocks a *system* (not just a
   reward), so the game keeps opening up. Players who ignore chapters are
   unaffected.
3. **Soft endgame = stewardship.** The late game is not "win"; it is
   passing things on: a city project, a company that outlives you, a
   mentee.
4. **Autonomy.** Every chapter has two or three routes (employee,
   landlord, entrepreneur, politician), so it is a ladder with branches,
   consistent with the housing and career design.

### The ladder: "from the bench to the mayor's chair"

| # | Chapter | Rough timing | Goals (examples) | Unlocks | Hook |
|---|---|---|---|---|---|
| 0 | **First 60 seconds** | Session 1 | Find your street, pick profession, pick a home on the rental map or a bench | Avatar, diary | Pillar 1 |
| 1 | **Settling in** | Day 1 to 3 | First wage, first lunch choice, first diary, first stamp, 3 days lived | Daily agenda, passport | Appointment: tomorrow's diary |
| 2 | **Getting by** | Week 1 | Rent paid 7 days, one regular place, one friend (acquaintance), first league entry | Street league, share cards | Competence + first social tie |
| 3 | **Making a living** | Week 2 to 4 | Reach regular seniority, save for a deposit, first challenge from a friend | Mortgage, career change (school) | Loss-free long goal: "my own place" |
| 4 | **Homeowner** | Month 1 to 2 | Buy a home, first upgrade, first tenant or housemate | Landlord tools, rental board, insurance | Status, ownership |
| 5 | **Entrepreneur** | Month 2 to 3 | Open a business (own or partnership), hire an NPC, reach 10 regulars | Staff, pricing, partnerships | Autonomy, "14 regulars" ties |
| 6 | **Neighbour** | Month 3 to 4 | Join a company or street team, contribute to a city project, vote | Council vote, city projects | Relatedness |
| 7 | **Civic figure** | Month 4 to 6 | Stand for council, pass a lever, finish a project (plaque) | Council seat, zoning | Status, shared goals |
| 8 | **Mayor / magnate** | Month 6+ | Hold a mayor's seat, or run a multi-city company, or own a Landmark chain | Mayor tools, **legacy** | Stewardship |
| 9 | **Legacy** | Open-ended | Found a foundation (pays a city project yearly), mentor 3 new players, sponsor a spotlight event | Plaques, title, heirloom cosmetics | Soft endgame, generativity |

Cities with no players run as NPC cities (design). Chapters 6 to 8 need a
city with players, so they are also a **reason to bring friends** and a
reason for the hot-city mechanic (section 3). In a village with one
player, the player is automatically mayor of a mini-council: offer it as
a "pioneer" chapter (a village founder gets a title and a plaque), which
turns sparse density into a feature.

### Seasons

- **Season = 3 months**, themed by real events (holidays, harvests, the
  Olympics). Contents: a free and paid cosmetic track (plan 33),
  a city-vs-city league, new passport stamps, a temporary map overlay.
- **Resets:** only the *league tables* restart. Properties, coins,
  titles stay. Optional **Fresh Start worlds** are *not* recommended: they
  split a thin player base. A "challenge mode" badge (OSRS Ironman style
  [20]) gives self-chosen difficulty without a second world.
- **No FOMO traps:** missed season cosmetics return in a later "archive"
  season (OSRS's design principle of protecting achievements [20]).

## 3. Human-to-human layers at low density

Density is the central constraint: "the world is the whole planet, so
even with millions of players most cities stay NPC-run". Design for a
player who may be the only human in their district.

**Principle: async first, synchronous as a bonus, NPC as backstop.**
Every social feature must give value when the other human is absent for
three days.

| Layer | What it is | Adds | Evidence | Abuse and controls |
|---|---|---|---|---|
| **Gifts (non-coin)** | Send a template postcard, a plant, a cosmetic item from your own inventory. No coins (backlog rule). | Reciprocity, relatedness | Monopoly GO built on gifting and trading duplicates [18] | Daily cap, only to acquaintances, items from a fixed catalog. No coin transfer, so no RMT channel. |
| **Visits and guest book** | Your avatar may "visit" a friend's home or shop. Preset greetings and stamps. | Relatedness, return trigger ("Anna visited") | Plausible; Habbo-style rooms. No hard data found | Templates only, block and mute (backlog safety). |
| **Notes at places** | Leave a templated tip on a real place ("great at 8am", "ask for the window seat"); upvoted. Shown to others who visit. | Social proof, meaning for the map | Comparable to Google Maps local guides (no data found) | Templates only, report, rate-limit, only public POIs. |
| **Help requests** | "Need a baker for 3 days", "Looking for a flatmate", disaster volunteers. Helper gets XP and a thank-you. | Reciprocity, purpose | Clash of Clans donations (design pattern; no figure found) | Reward cosmetic/XP, never coins; per-day caps. |
| **Employer / employee** | Your avatar works at another player's business (design exists). Wage in coins from owner via ledger. | Real stakes, long ties | Torn/EVE show organisation drives longevity [19][23] | Wage floor; flag circular pay between linked accounts (alt farming). |
| **Co-ownership, households** | 2 to 4 players share a home or a business | Obligation, ties | Same | Fixed shares in the ledger, voluntary contributions visible only as totals (backlog). |
| **Companies** (guild equivalent) | Named group with a shared city project fund, chat by templates only, company league | Belonging, status, goals | The social-features-predict-longevity result in an MMO log study [26] (selection caveat) | Size cap early, kick/leave, no free text. |
| **Street and city leagues** | Weekly brackets of 20 to 30 comparable players or streets | Competition, status | Duolingo leagues, segmented by engagement to avoid discouragement [17] | Bracket by activity, not wealth. Cheating is pointless because rewards are cosmetic. |
| **Local clustering** | New players are offered *the best nearby "hot" city* (a recent player cluster) as an optional home; "seasonal capital" is a city the game highlights this month (banner, event, +demand) | Density, so that chapters 6 to 8 are reachable | Pokémon GO Community Day and raids are scheduled gatherings [25]. Pandemic-era remote raiding was found less satisfying for socially oriented players [25] | Spotlight is rotation-based; players may decline. Real-world residence is never required. |
| **Real-world meetups** | Opt-in "I'm here too" check-ins; later, organiser-created meetups at public places | Strongest bond, share value | Pokémon GO raids coordinated in person [25] | Backlog rules: coarse cells, delayed public position, public places only, no private property, no minors in meetups, no live location. **Later**, not v1. |
| **Rivalries and leaderboards** | City vs city, street vs street, "Beat my street" challenge (plan 32) | Status | Duolingo, EVE | No public shaming; show totals; exclude tiny samples. |
| **Mentoring** | A veteran adopts a newcomer in the same city ("buddy"), both get a title/cosmetic | Onboarding, generativity (chapter 9) | Common in MMOs; no figure found | Veteran must have N days and no flags; the buddy list is by consent. |

**Seeding density.** (a) The onboarding offers 3 homes in the player's
own city and *also* "a lively city near you" if the player's city has
fewer than a threshold of players. (b) Public leaderboards use *regions*
(the city, the metro area, the country) so that a lone player always has
a rank somewhere. (c) NPC neighbours get simple personalities and appear
in the diary ("Marta from number 12 waved"); label them as locals, not as
players, so we never fake humans. (d) Referral and challenge links
(plan 32) pull friends into the same district via "Move in next door".

**Honest uncertainty.** I could not find a rigorous number linking
specific social features to D30 retention in comparable games. Treat the
social layer as a *hypothesis to measure*: ship companies/help requests
behind an experiment flag and compare week-1 social-tie cohorts on D30
with a holdout, being careful with selection effects [26].

**Anti-abuse summary.** Templates only (no free text); no coin gifts
(only market trades inside the price band and capped project
contributions); alt-account heuristics; per-account caps; reports and
block; no automatic bans on a hunch. These are all consistent with the
safety rules already in the backlog.

## 4. Casino and minigames with virtual coins

### 4.1 Legal position (not legal advice)

The usual three-part test: **consideration (stake) + chance + prize of
value**. Terrastead's decisive fact is that coins **cannot be bought with
or cashed out for real money**, so, as far as the stake is concerned,
nothing of real-world value is risked and nothing is won. Where that
holds, free-to-play "social casino" is outside gambling law in most
places, but the margins matter.

| Jurisdiction | Position | Consequence for us |
|---|---|---|
| **EU, general** | Gambling is regulated nationally. Free-to-play play-money games are generally outside gambling laws, but loot boxes/virtual currency are a live consumer-law topic (section 6). | Do not rely on one EU answer; check each launch market. |
| **Hungary** | Act XXXIV of 1991 on Gambling Operations governs; remote gambling is covered, including foreign-organised activity accessible from Hungary; online licensing opened in 2023 under the SZTFH [5]. The summaries I found do not address free/play-money games. Arcade machines "serve only entertainment purposes" and need only notification [5]. **(verify)** | The statutory definition turns on stakes and prizes, so a no-stake, no-prize game *probably* falls outside. Get a Hungarian counsel opinion before any "casino" branding. Avoid the word casino regardless. |
| **UK** | The Gambling Commission's long-standing view: virtual currency or chips won in social gaming are not "money or money's worth" unless they can be converted to cash or traded for items of value; if they are tradeable or used as a de facto currency, a licence is needed [4]. | The **trade-ability of our coins matters**. Plots are traded P2P in a ±50% band and rent is paid in coins, so coins are a *transferable store of value*. This is the crux: it needs a lawyer, and it is a reason to keep casino games out. |
| **US** | *Kater v. Churchill Downs* (9th Cir. 2018): in Washington, virtual chips that extend the privilege of playing were a "thing of value", so Big Fish Casino was illegal gambling even without cash-out; the case settled for $155M [1][3] (one report cites a different figure, so check the order). Washington's regulator now cites it [2]. Many other states have different statutes. | Kater turned on players *buying* chips with money. Our coins are not purchased, so the key fact is absent. But **any path from money to coins** (a purchase, a subscription stipend, a gift of Citizen+ paid in coins, a refund) would recreate it. This is the strongest argument for the "no money to coins" rule, which is already in the design. |
| **Belgium** | The Gaming Commission ruled in 2018 that paid loot boxes were gambling; EA and Blizzard changed their Belgian offerings [6]. | Applies to *paid* random items. We have none and must not add any. |
| **Netherlands** | The Council of State overturned the regulator's penalty on EA's FIFA packs: opening those packs was not a game of chance in that setup, a fact-specific ruling [6]. | Not a safe general precedent; do not sell random items. |
| **Australia** | Mandatory minimum **R18+** for games with simulated gambling, and **M** for chance-based paid items; consumer labels such as "High-impact simulated gambling" [7] (the commencement date should be checked on the official page; the owner's brief says 2024). | A casino module in the main product would make the whole game R18+ in Australia, or force a separate product. |
| **Ratings** | PEGI: games that simulate casino games of chance carry the gambling descriptor and are rated 18 [8]. IARC feeds the stores; I did not confirm IARC's exact mapping. | One 18+ rating for the whole game is incompatible with the family plan, schools and minors. |
| **Stores** | Google Play restricts apps with simulated gambling (social casino, virtual slots) from non-licensed developers, and requires age-gating and an AO/IARC-equivalent rating [9]. Apple's guidelines treat real-money gambling under 5.3.4; "simulated gambling" is an age-rating questionnaire category [10] (I could not confirm Apple's current wording). | A casino could block distribution as a store app and push us to the web only. |

**Coin transfers and the gray market.** Coin transfer between players is
the biggest threat to the legal position and to the economy. Even
without an official exchange, a transferable coin can be sold for money
on a black market, which is what Jagex fights in OSRS: it prohibits
games of chance and "dicing" for in-game gold precisely because they
are bound up with real-world trading [20]. Anti-money-laundering analysts
also observe that games whose items can be exchanged into fiat resemble
virtual-currency exchanges [28]. Terrastead already limits P2P to market
sales in a ±50% band and capped project contributions. **A casino with
PvP stakes (poker, dice duels) would defeat those controls**: losing on
purpose is a free coin transfer to an alt. So PvP wagering is a hard no.
A house-vs-player game does not move coins between players, but it
adds a place where coin value is concentrated and discussed, which
raises the pressure on the no-cash-out rule.

### 4.2 If it were built anyway: design requirements

For completeness, the minimum standard if the owner decides to build a
house-vs-player chance game despite the above:

- **Separate, adult-only module**, behind verified 18+ age assurance,
  region-gated (not offered where counsel says no, e.g. Australia and
  Belgium until reviewed), and excluded from the family plan.
- **Server-side only.** Outcome from a CSPRNG on the server. Never from
  client time or client seeds alone.
- **Provably fair (commit-reveal).** Server publishes `H = SHA-256(server_seed)`
  before play; the player supplies `client_seed`; result =
  `HMAC(server_seed, client_seed || nonce)`; the server reveals
  `server_seed` after rotation so the player can verify. Log every round
  in the ledger.
- **House edge as a coin sink** (e.g. 2 to 5%), published per game (pillar 5).
- **Limits:** low per-bet cap (e.g. 1% of the median daily wage), daily
  loss cap, session cap with a visible clock, mandatory cool-down after
  loss limit, self-exclusion switch, no "double or nothing" chasing, no
  near-miss animations, no autoplay.
- **No money near it:** no purchases, no coin stipend, no ads, no
  "refill" offers, no coin gifts into it, no leaderboard of biggest wins,
  no share cards of wins.

### 4.3 Ethics (candid)

Casino mechanics are the best-documented engagement hack and the worst
fit for the pitch ("Play the world", indirect, no guilt). Variable-ratio
rewards, near-misses and loss chasing exploit exactly the minority of
players who are vulnerable, and the revenue-equivalent in a coin game
is the *coins of the most compulsive players*. It also contradicts the
design rule "no guilt" and creates a story ("they added a casino to a
city game") that regulators, the press and stores notice. The economy
does not need it: sinks already exist (taxes, upkeep, travel, insurance,
education, cosmetics).

### 4.4 Recommended alternatives

| Idea | How it works | Why safe |
|---|---|---|
| **Daily world riddle and map puzzles** | Plan 32; same for everyone; time-to-solve share card | Skill, no stake |
| **Forecast league (real events)** | Free predictions on real data we already hold (tomorrow's rain in a city from the GFS pipeline, a quake magnitude band from USGS, local temperature). Points by Brier score, weekly table, cosmetic prizes | Skill and knowledge; no coins staked; reuses reality data |
| **Civic raffle ("City Draw")** | Free tickets earned by civic acts (voting, volunteering, regulars); the prize is a *non-coin* honour: name a bench, a plaque line from templates, a spotlight day. Optional coin-funded *project* where tickets are not bought | No consideration, no cash-valued prize |
| **Skill minigames with cosmetic rewards** | Trivia about local places (from the Wikidata dump), parking/delivery "driving test", a stock-room tetris for business staff. Result = XP or cosmetic | Skill-based, no chance for value |
| **Simulated race viewing** | Watch tram/horse "derbies" as ambience; pick a winner *for points only* | If coins are not staked it is not simulated gambling in the rating sense **(verify)** |
| **Coin sinks that are fun** | Charity auctions where the winner funds a city project and gets a plaque (a sink with status), lavish festivals | Status, not chance |

## 5. Ownable vehicles and driving

### 5.1 Is a drivable browser car realistic on our data?

- **Technically yes, in the small.** Slow Roads shows a three.js/WebGL
  driving game with endless procedural scenery, recycled geometry and
  "cheap vehicle physics" running in a browser [27]. Rapier has a
  built-in raycast vehicle controller [27], and arcade racers built on
  three.js and Rapier exist [27]. For terrain height queries, a BVH
  (three-mesh-bvh) is the standard fix for slow mesh raycasts [27].
- **Two physics options:**
  1. **Kinematic on the road graph** (the car follows a polyline
     with speed, steering offset within the lane, simple collision
     with other traffic by distance). Reuses the road ribbons and terrain
     height that exist. No physics engine. Feels like a sightseeing
     ride. Cost: **S/M**.
  2. **Free-roam dynamics** (Rapier raycast vehicle or cannon-es)
     with a terrain collider. Cost: **L**, mostly in data, not in code.
- **What breaks with free roam:**
  - *Ground mesh gaps.* Our isometric map is built to look right from
    above: seams between terrain tiles, road ribbons and plots are
    invisible at that angle but visible at eye level.
  - *Building interiors and facades.* Buildings are extruded, low-poly
    shells: no doors, no interiors, no lit-window texture detail at
    5 m. Driving through a wall is a collision-mesh question for every
    footprint.
  - *LOD at street level.* The renderer's LOD and chunking are tuned for
    zoomed-out views. Street level needs high-res near chunks, fog and a
    ~500 m to 1 km draw distance, instancing for trees and cars, and
    streaming of nearby tiles faster than a car travels (a car at
    100 km/h crosses a 200 m chunk in ~7 s).
  - *Crowd and traffic* (plan 37) are drawn larger than life for
    isometric readability. At eye level they look wrong and need a
    second asset set.
  - *Multi-user sync.* Free roam is real-time; our model is hourly ticks
    and indirect control. A car in a shared world would need a
    non-authoritative "ghost" design to avoid cheating and bandwidth
    cost.
- **Fuel and range.** Driving sims show that fuel realism is best as an
  option. Euro Truck Simulator 2 models consumption by RPM and load but
  players choose a realistic setting and mod real fuel prices [27];
  heavy realism frustrates some players [27]. For Terrastead, realism
  should live in **economics**, not in the cockpit:
  `fuel_cost = km × l_per_100km × local_fuel_price`, deducted
  automatically on commutes (the design's "Vehicles & fuel" category 8
  already maps to `amenity=fuel`). A player-run **petrol station** is a
  business (customers = passing cars). Add electric vehicles as a trade-off
  (lower running cost, charging network). No refuelling minigame, no
  "empty tank" failure (no-guilt rule).

### 5.2 Verdict

**Worth it as ownable objects and a ride-along camera; a free-roam
driving mode is a burden now.** The owner's "self-driving" is already the
avatar's commute (plan 37 trips).

### 5.3 Minimal experiment (2 weeks)

1. **Garage (S):** cars as inventory items: purchase, upkeep, speed
   class, fuel cost, a cosmetic colour; the commute uses the best car you
   own (design already lists vehicles as a sink).
2. **Ride-along camera (S/M):** attach the camera to the trip layer's
   vehicle at street level (chase and hood views) for one city, one road
   type, in daylight, with fog. No physics. Success criteria: p95 frame
   time under budget on a mid phone; no visible ground gaps along the
   most-used commute routes; testers say the view is worth sharing (share
   card of the commute).
3. **Gate to a driving mode (only if 2 succeeds):** a kinematic "Sunday
   drive" along a chosen road polyline, with a Slow Roads-like relaxed feel
   and no collisions beyond other traffic. Free roam stays "later".

## 6. Ethical boundaries and regulation for "addictive" design

### 6.1 Rules and risks (what regulators actually say)

- **EU, DSA Article 28 guidelines (14 July 2025).** Voluntary, but the
  Commission uses them as a benchmark for compliance with minors'
  protection. They aim to stop commercial-literacy exploitation,
  including through certain virtual currencies and loot boxes, and
  recommend transparent, age-appropriate economic information and avoiding
  intermediate virtual currencies [12].
- **EU CPC Network key principles on in-game virtual currencies
  (21 March 2025).** Non-binding; they treat currencies as representations
  of real-world value when they serve mainly as a payment method; they ask
  for clear prices, **avoiding several currencies in the same game**, and
  consumer-friendly defaults; currencies *only earnable by play* are out
  of scope [11]. This was issued with an enforcement action against Star
  Stable [11]. **For us:** coins are earn-only, so mostly out of scope.
  **Do not add a premium currency**; price every supporter product in
  real money.
- **EU Digital Fairness Act (proposal published 11 Nov 2026; not law).**
  Reported contents: a dark-patterns ban with an annex of practices,
  odds disclosure and an under-18 ban for paid loot boxes, minors'
  virtual coins disabled by default, a duty to let users **switch off
  compulsive-use features such as autoplay and streaks**, fines up to 6%
  of turnover [13]. This is based on secondary reporting; read the
  official text. **For us:** make streaks and nudges switchable, and never
  design for minors' spending.
- **UK ICO Children's Code.** Its nudge standard names reward loops "like
  streaks" as a technique to assess; game guidance says to document the
  risk of time-limited offers and to provide break prompts and not to harm
  well-being [14]. The ICO is reviewing mobile games' design in 2025 to
  2026 [14].
- **UK Online Safety Act.** Ofcom's children's codes were in force from
  25 July 2025 for user-to-user and search services, with highly effective
  age assurance for the riskiest services [15]. Our no-free-text design
  (templates only) puts us in a low-risk category; do the risk assessment
  anyway.
- **US FTC.** Epic Games paid $245M in refunds for dark patterns that led
  to unintended purchases and for locking accounts of disputing customers,
  within a $520M package that also included $275M for COPPA [16].
- **Apple/Google and ratings** (section 4.1).

### 6.2 "Engaging, not exploitative": rules for Terrastead

1. **No pay-to-skip.** Study times, shifts and travel are *work*, not
   timers to buy off. No real-money shortcut, ever.
2. **No loss-aversion countdowns tied to money or purchases.** Streaks
   carry no coin loss; protection is earned; users can switch streaks
   off.
3. **No premium currency, no random paid items, no odds-based
   purchases.** Everything for sale shows a real price and the exact
   item.
4. **No dark patterns in the shop:** no pre-ticked boxes, no hidden
   cancel, no confirmshaming, no fake scarcity, cancel as easy as sign-up
   (see monetization research on Landmarks cancel).
5. **No chance-for-value anywhere** (section 4) and no coin staking.
6. **Notifications:** opt-in only, at most 1/day, never at night local
   time, never a guilt or fear message ("your avatar misses you").
7. **Daily end:** the diary's last line says "done for today", and the
   agenda truly ends. No infinite feed or "one more" bait.
8. **Minors:** age gate at sign-up; under-16 accounts get no leaderboards
   with names, no P2P trade, no shop, no notifications; parental
   settings by default; no behavioural ads.
9. **Break prompts** after long sessions; a visible "play time today".
10. **Transparency:** publish the economy and the rules (pillar 5), keep
    the monthly economy report, and keep a public "design ethics" page.
11. **Reward effort, not obligation:** gifts and help create goodwill, but
    no public shaming and no "X is waiting for you" pressure.
12. **Measure well-being, not only retention:** track D1/D7/D30, but also
    sessions per day, late-night play and "return after a break" and cap
    any feature that boosts only compulsive use.

## 7. Open questions

- Hungarian and UK counsel opinion on coin transferability (plots, rent)
  and its effect on any chance mechanic. This is the single biggest legal
  unknown.
- Age policy: is the product 13+, 16+ or 18+? It affects leaderboards,
  trade, notifications and the DFA exposure.
- Whether to run "spotlight city" rotation automatically or with a
  player vote.
- How much of the driving camera can reuse plan 37 trips without a new
  asset set (spike).
- Which first metric defines success: D7 retention, D30, or "days with a
  decision made".

## 8. Ranked recommendations

| # | Idea | Player value | Retention effect | Build cost | Risk | Recommendation |
|---|---|---|---|---|---|---|
| 1 | **Daily agenda of pending decisions + end-of-day tally** (appointment without guilt) | High: gives a reason to open the game | High (habit core) | M | Low (watch compulsive design) | **Do now** |
| 2 | **Life chapters / ladder** (section 2) with achievements and unlocks | High: direction and pride | High (long-term arc, month 1 to 6) | M | Low | **Do now** |
| 3 | **City projects + pioneer chapter + hot-city seeding** | High: shared goals despite low density | High for D30 (hypothesis) | M | Low | **Do now** |
| 4 | **Daily world riddle + Forecast league** (free, skill, real data) | Medium-high: fun, shareable | Medium-high (Wordle/GeoGuessr pattern), also growth | S/M | Low | **Do now** |
| 5 | **Weekly street/city leagues** in small brackets | Medium-high: status | Medium (Duolingo-like) | M | Low-medium (discouragement; segment) | **Do now / experiment** |
| 6 | **Companies, partnerships, employer-employee** | High: belonging | High over months | L | Medium (alt farming) | **Experiment** |
| 7 | **Cars as garage items, fuel as a cost line, player petrol stations** | Medium: ownership | Medium | S/M | Low | **Experiment** |
| 8 | **Ride-along street camera on avatar trips** | Medium-high: delight, shareable | Medium | S/M | Low (perf) | **Experiment (2 weeks)** |
| 9 | **Seasons (cosmetic, no resets) + spotlight city** | Medium: events | Medium | M | Low | **Experiment, after 1 to 3** |
| 10 | **Async gifts (non-coin), visits, notes, help requests, mentoring** | Medium | Medium (hypothesis) | M | Medium (abuse; templates mitigate) | **Experiment** |
| 11 | **Streaks ("days lived") with earned protection, switchable** | Medium | Medium | S | Medium (ICO/DFA targeting) | **Experiment** (build the off switch first) |
| 12 | **Self-chosen challenge modes** (OSRS Ironman style) | Medium for veterans | Medium-low | S/M | Low | **Later** |
| 13 | **Collections** (street-level album, regulars) | Medium | Medium | S | Low | **Do now** (cheap) |
| 14 | **Real-world meetups / "I'm here too"** | High but narrow | Medium | M/L | High (safety, privacy) | **Later** |
| 15 | **Free-roam driveable car** (physics, FPS) | Medium: spectacle | Low-medium | L | Medium (perf, asset gaps) | **Later** (only after 8) |
| 16 | **Civic raffle with non-coin prizes** | Low-medium | Low | S | Low-medium **(verify)** | **Later** |
| 17 | **Casino: house-vs-player coin games** (slots, roulette, dice) | Medium for few | Medium (short-term) | M | **High** (ratings, stores, gray market, ethics) | **No** |
| 18 | **PvP wagering** (poker, duels) | Low | Low | M | **Very high** (RMT laundering) | **No** |
| 19 | **Premium currency, paid random items, pay-to-skip** | None for players | Short-term revenue only | S | **Very high** (CPC, DFA, FTC) | **No** |
| 20 | **Sticker-pack-style variable rewards** | Low | Medium | S | Medium-high (loot-box optics) | **No** (use deterministic collections) |

## Citations (accessed 2026-12-11)

1. *Kater v. Churchill Downs Inc.*, 9th Cir. 2018 - https://law.justia.com/cases/federal/appellate-courts/ca9/16-35010/16-35010-2018-03-28.html
2. Washington State Gambling Commission, "Regarding Virtual Casinos" - https://wsgc.wa.gov/node/10626
3. Big Fish settlement, $155M - https://www.womblebonddickinson.com/us/node/20700 ; https://news.bloomberglaw.com/class-action/churchill-downs-others-settle-gaming-app-suit-for-155-million ; discrepancy noted at https://www.casino.org/news/big-fish-games-lays-off-staff-as-judge-approves-155-million-settlement/
4. UK Gambling Commission, digital and virtual currencies - https://www.gamblingcommission.gov.uk/licensees-and-businesses/guide/page/digital-and-virtual-currencies ; Osborne Clarke analysis - https://osborneclarke.com/insights/virtual-currencies-esports-and-social-gaming-a-fresh-look-at-the-boundaries-between-gaming-and-gambling-in-the-uk ; CMS summary - https://cms.law/en/gbr/legal-updates/gambling-commission-clarifies-position-on-virtual-currencies-esports-and-social-gaming
5. Hungary: CMS gambling guide - https://cms.law/en/int/expert-guides/cms-expert-guide-to-gambling-laws-in-cee/hungary ; statute (Act XXXIV of 1991) - https://njt.jog.gov.hu/jogszabaly/1991-34-00-00 ; online market opening - https://ceelegalmatters.com/hungary/20759-hungary-opens-its-online-sports-betting-market-from-2023-and-sets-licensing-conditions
6. Belgium: https://www.pcgamer.com/belgiums-gambling-commission-rules-against-loot-boxes-in-overwatch-fifa-18-and-csgo/ ; Netherlands: https://cms.law/en/nld/legal-updates/Dutch-court-rules-fifa-loot-boxes-not-a-game-of-chance-revokes-EA-penalty
7. Australian Classification, gambling-content minimums - https://www.classification.gov.au/about-us/media-and-news/news/new-mandatory-minimum-classifications-for-gambling-games-content ; https://classification.gov.au/classification-ratings/new-classifications-for-gambling-content-video-games
8. PEGI labels - https://www.pegi.info/what-do-the-labels-mean ; paid random items notice - https://pegi.info/bg/node/67
9. Google Play, Real-Money Gambling, Games and Contests - https://support.google.com/googleplay/android-developer/answer/9877032 ; https://play.google.com/intl/en/about/restricted-content/gambling/
10. Apple App Review Guidelines - https://developer.apple.com/app-store/review/guidelines/
11. CPC Network key principles on in-game virtual currencies (21 Mar 2025) - https://www.reedsmith.com/articles/qas-on-the-eu-consumer-protection-authorities-joint-guidance-paper/ ; https://commission.europa.eu/news-and-media/news/european-commission-hosts-stakeholders-talks-application-cpc-networks-key-principles-games-virtual-2025-06-03_en
12. DSA Article 28 guidelines on minors (14 Jul 2025) - https://digital-strategy.ec.europa.eu/en/library/commission-publishes-guidelines-protection-minors
13. Digital Fairness Act proposal (reported) - https://www.ghacks.net/2026/11/11/eu-proposes-digital-fairness-act-to-ban-dark-patterns-and-let-users-turn-off-streaks-and-autoplay/ ; https://thenextweb.com/news/eu-digital-fairness-act-loot-boxes-dark-patterns ; https://commission.europa.eu/law/law-topic/consumer-protection-law/review-eu-consumer-law_en
14. ICO games guidance - https://ico.org.uk/for-organisations/childrens-code-hub/top-tips-for-games-designers-how-to-comply-with-the-children-s-code ; https://ico.org.uk/about-the-ico/media-centre/news-and-blogs/2025/12/children-s-online-privacy-in-mobile-games-under-spotlight
15. Ofcom children's protection - https://www.ofcom.org.uk/online-safety/protecting-children/new-rules-for-a-safer-generation-of-children-online ; https://www.whitecase.com/insight-alert/uk-online-safety-act-protection-children-codes-come-force
16. FTC v. Epic Games - https://www.pbs.org/newshour/nation/fortnite-maker-epic-games-to-settle-ftc-case-pay-520-million-in-penalties-and-refunds ; https://www.gamespot.com/amp-articles/epic-games-agrees-to-pay-500-million-in-fortnite-ftc-case/1100-6510151/
17. Duolingo: https://www.lennysnewsletter.com/p/duolingo-streaks ; https://blog.duolingo.com/improving-the-streak ; https://www.deconstructoroffun.com/blog/2025/4/14/duolingo-how-the-15b-app-uses-gaming-principles-to-supercharge-dau-growth
18. Monopoly GO: https://www.scopely.com/en/news/reflecting-on-the-journey-of-monopoly-go ; https://fastcompany.com/91150220/addictive-design-mobile-game-monopoly-go-scopely
19. Torn City: https://mmohuts.com/review/torn
20. OSRS: https://www.gamesradar.com/games/mmo/how-did-the-most-timeless-mmo-hit-a-new-peak-of-240-000-players-12-years-after-launch-protecting-peoples-achievements-and-progression-while-preventing-fomo ; https://oldschool.runescape.wiki/w/League ; https://oldschool.runescape.wiki/w/Update:Games_of_Chance_%26_RWT ; https://gamesradar.com/games/mmo/after-burning-down-an-iconic-mmo-casino-old-school-runescape-spends-2-years-crafting-a-new-anti-gambling-bomb-because-deathmatching-was-a-huge-source-of-real-world-trading
21. Animal Crossing: https://thenextweb.com/news/we-got-5-game-devs-to-explain-why-animal-crossing-is-so-damn-good ; https://screenrant.com/animal-crossing-new-horizons-daily-tasks-guide/
22. Wordle: https://www.smithsonianmag.com/smart-news/heres-why-the-word-game-wordle-went-viral-180979439/
23. EVE Monthly Economic Report - https://www.eveonline.com/news/view/monthly-economic-report-april-2026
24. Self-determination theory: Ryan, Rigby, Przybylski, "The Motivational Pull of Video Games" - https://link.springer.com/content/pdf/10.1007%2Fs11031-006-9051-8.pdf ; later work - https://pmc.ncbi.nlm.nih.gov/articles/PMC5624294
25. Pokémon GO: https://faculty.washington.edu/aragon/pubs/PoGoRaids_CHI2019.pdf ; https://arxiv.org/pdf/2202.05185 ; https://techcrunch.com/2016/07/15/pokemon-gos-retention-rates-average-revenue-per-user-are-double-the-industry-average ; https://amplitude.com/blog/2016/10/27/pokemon-go-lost-players-won-game
26. Social features and longevity in an online game (51k players) - https://arxiv.org/abs/1702.08005 ; Naavik on clan features - https://naavik.co/f2p-mobile/building-clan-features/
27. Driving: Slow Roads - https://web.dev/case-studies/slow-roads ; Rapier raycast vehicle - https://rapier.rs/javascript3d/classes/DynamicRayCastVehicleController.html ; three.js + Rapier racer example - https://discourse.threejs.org/t/m-drive-a-three-js-arcade-racer-with-rapier-physics-nitro-and-cinematic-stunts/96147.md ; BVH raycast advice - https://discourse.threejs.org/t/raycaster-intersectobject-on-big-terrain-work-very-slow-heavy-load-on-the-processor/24398.md ; ETS2 fuel - https://tvtropes.org/pmwiki/pmwiki.php/VideoGame/EuroTruckSimulator ; https://steamcommunity.com/app/227300/discussions/0/684839199833908990
28. RMT and AML: https://rusi.org/publication/rusi-newsbrief/gaming-system-money-laundering-through-online-games ; https://lawreview.syr.edu/wp-content/uploads/2022/01/1487-1512-Kelly.pdf

**Source caveats.** Search summaries (not full-text reads) back most legal
points; Hungarian free-game treatment, Apple's current wording, IARC's
mapping, the exact Australian commencement date, the Kater settlement
figure and the DFA contents (secondary reporting) are unverified. No
independent per-feature D30 numbers were found for guilds, gifts or
meetups.
