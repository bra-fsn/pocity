# Terrastead — game design basics (v0.3)

*Working title. This is a starting point to iterate on, not a spec.*

## Pitch

The real world, as a shared isometric city builder that never ends. Every
real building is a property someone owns: at first the simulated
residents, companies and cities, then more and more players. Players work,
live, rent, trade, open businesses and run cities together. The world
follows reality: real wages, real prices, real disasters, all with a lag.

Motto: **Play the world.**

Public entry point: **https://terrastead.world**. Opening it drops you
straight into the live world, with no sign-up wall (see Spectator mode).

## Pillars

1. **Your real street, playable in 60 seconds.**
2. **Everything is shared.** One world, one coin.
3. **Indirect play.** You set things up, and the world runs while you're

   away.
4. **Reality drives the world.** It has no start and no end. Real data

   and real events keep changing it.
5. **Small, legible rules.** Every number the game uses is public and

   explainable in one sentence.

## The world is full from day one (decision)

- **Real buildings stay.** Every OSM building exists from the start, and
is owned by an **NPC actor**: residents, companies or the municipality,
in shares taken from real statistics.
- **Players buy, sell and rent existing buildings** from NPCs and from each
other. Ownership changes never change the geometry.
- **Upgrades are visible, not structural**:
  - condition and quality (paint, roof, garden, signs, lit windows);
  - business signage;
  - floors, up to the zoning cap the council sets.
- **Building from scratch** happens only on **real empty land**:
landuse areas with no buildings, brownfields and parking lots. There the
growth path is a one-storey building on part of the plot, then more
footprint, then more floors.
- **NPC ownership is implicit, so it costs nothing to store.**
  - A plot with no database row belongs to the city's NPC market.
  - Its state (owner type, value, rent, condition, vacancy) is a **pure
  function** of the plot's attributes, the city's reality snapshot, the
  event history and a per-plot random seed. It is computed on demand and
  never stored.
  - A row is written only when a player touches the plot: buys it, rents
  it, or opens a business there.
  - So the server stores per player activity, not per building. The
  planet's hundreds of millions of buildings cost nothing until someone
  plays there.
- **NPC activity is aggregate.** Each city has a handful of numbers per
tick: price index, vacancy rate, demand per business category,
employment. That is a few million numbers for the whole planet, trivial
to compute hourly.
- **Visible life is generated on the client.** Pedestrians, cars, lit
windows and open shop signs are drawn procedurally from the city's
aggregates plus a seed. Every viewer sees a busy city, and the server
pays nothing for it.
- Cities with no players run themselves this way, with an NPC council
using default rules derived from real national data.
- **Stable plots.** The game imports OSM once into its own plot registry
(cadastre), with stable ids and frozen geometry. Later OSM updates apply
only to NPC-owned and unclaimed plots. A player's plot never changes
shape under them. Conflicting updates are skipped and logged.

## Coins: one global currency

- **Faucets** (coins created):
  - **the starter grant**, the same for everyone. It is worth about one
  month of rent plus food in a median-priced city, so it lasts about a
  week in Monaco and about three months in a village: where you start
  is a real choice. There is no free first plot. The first session ends
  with picking a home on the rental map, a cheap home bought with a
  mortgage, or a park bench.
  - **wages**, paid hourly while the avatar is at work;
  - spending by NPC residents at player businesses.
- **Sinks** (coins destroyed):
  - buying from NPCs, and rent paid to NPC landlords;
  - **living costs and leisure**: food, fun, comfort (see Avatars) spent
  at NPC businesses (when spent at a player business it is a transfer
  instead, which is the point);
  - vehicles (car, motorbike, bike): purchase and upkeep, for faster
  commutes;
  - education fees (see Careers);
  - cosmetics: building looks and decorations from a fixed catalog;
  - taxes, when the city spends them;
  - upkeep, repairs and construction;
  - bank interest;
  - travel.
- **The NPC market is the balancing lever.** NPC buy and sell prices and
NPC demand can be tuned, so the total coin supply per active player
stays roughly stable. Log the supply every tick.
- **Real price levels.** Every price (plots, rent, goods, wages) is the
local real-world value, converted to coins at **PPP**. So Monaco is
expensive and a Hungarian village is cheap, and there are no exchange
rates in the game.

## Adaptive NPCs: the game plays itself

NPCs are **filler**. They fill whatever players don't, so the world feels
the same with 0 players or 10 million.

- **Demand comes from reality, not from the player count.**
  - A city's population and spending per head come from real data.
  - Each player avatar *replaces* one simulated resident. It does not add
  one.
  - So total demand in a city stays the same as players join; it just
  shifts from NPC wallets to player wallets.
- **NPC supply shrinks as player supply grows.** For each city and
business category, NPC capacity is the real demand minus player
capacity, plus a little slack.
  - Players take market share from NPC businesses first, so the early
  game is easy.
  - Players compete with each other only once a category is saturated.
  - Customers are split by attractiveness (price, quality, distance).
- **The NPC market is the buyer and seller of last resort.** It always
quotes buy and sell prices, with a spread, so a player can always sell,
at a discount. Land never freezes.
- **Spread (recommended):**
  - The NPC market sells at 100% of market value and buys back at 85%.
  - If a property is sold back within 30 days of buying it, the game pays
  only 75%. This stops quick flipping.
  - Damaged buildings are valued minus their repair cost.
  - Player-to-player sales are free-priced, within ±50% of market value
  (which stops coins being moved to alt accounts). They pay a 2% transfer
  tax to the city.
  - So buying is safe enough to try, but flipping doesn't pay; holding,
  improving and renting do.
- **Activity doesn't drop as players buy from the game.** Every NPC role a
player takes over is still a resident, a shop or a landlord. The world
only changes who controls it.

## Careers: professions (the main faucet)

- At sign-up you pick a profession from a short list based on ISCO-08,
the international occupation classification: about 30 jobs such as
nurse, teacher, driver, programmer, cook or builder. Some professions
require an education tier (none, vocational, degree).
- **Your wage is the real local wage for that profession**, in coins at PPP.
- **Your avatar works at a real building of the matching kind**: a hospital
for a nurse, a school for a teacher. It commutes there, which makes the
map matter. It can also work at a *player's* business of that kind, at a
wage the owner sets, which must be at least the local minimum.
- **Evolving: three seniority levels per profession** (junior, regular,
senior).
  - You level up through days worked.
  - Pay follows the real wage distribution: roughly the 25th, 50th and
  75th percentiles of local pay for that job.
- **Changing profession:**
  - enrol at a **real school or university building** (OSM
  `amenity=school/college/university`);
  - pay a fee (a sink);
  - study for N real days. You earn a part-time wage meanwhile and
  attend lessons in that building as part of your routine;
  - you then start the new profession as a junior.
- **Entrepreneur.** Running your own business replaces the wage with
profit. It is a separate path, open to anyone with a home (renters
included).

## Housing: four ways to live

- **Homeless.** It costs nothing and you pay no tax. The avatar sleeps in
parks and on benches, and has a small penalty (slower to recover,
cannot run a registered business). It is a valid way to start and save
money.
- **Renter.** Find a home on the **rental map**, which works like a
holiday-rental search, and pay rent daily.
  - Zoomed out, districts show bubbles with the count of available
  rentals and a price range.
  - Zoomed in, each building shows a price pin.
  - Filters for size, price and distance to your workplace.
  - It scales because counts are per-tile aggregates served with the map,
  and NPC vacancies are part of the computed state, so they cost no
  storage.
- **Owner.** Buy a building and live in it. You pay property tax.
- **Landlord.** Own more than you live in, and list the rest.
  - Rental listings sit on a per-city board.
  - NPC renters fill vacancies with a probability that depends on your
  price versus the local market rent.
  - Players can rent too, and get priority.
  - This is realistic enough without simulating people's preferences.

## Location and travel

- Your avatar is always somewhere physical.
- **Remote ownership is allowed.** A Monaco player can own and rent out a
Hungarian flat without going there.
- **Living somewhere requires being there.** Moving your home means
travelling.
- **Travel between cities is sped up ×24**: one real hour equals one day
of travel. Following your avatar still looks like normal walking, while
the route on the map moves quickly. The modes, using real distances:
  | Mode | Cost | Monaco to Budapest, about 1,200 km |
  |---|---|---|
  | Walk | Free | About 10 hours |
  | Bus or train | Coins | About 1 hour |
  | Flight | Most coins | About 15 minutes |

  The ×24 factor is a single tunable constant.
- In-city movement (commuting, errands) is part of the daily routine and
automatic.

## Avatars: indirect control

You set the profession, hobbies and budget. The avatar follows a
local-time routine (home, work, lunch, hobby, home) and spends money at
real businesses that players or NPCs run.

**Three needs drive spending: food, rest and fun.** Each runs from 0 to
100 and decays over time.

- **Food** comes from groceries and restaurants. A free soup kitchen
exists for anyone broke.
- **Rest** comes from your home. Being homeless or in a poor home
restores less.
- **Fun** comes from leisure, cafés and travel, matched to your hobbies.

Low needs reduce work output (wage and XP). That is why people spend, and
where player businesses get their customers. The budget setting caps
daily spending.

### The bond: your little person in the real world

The goal is a Tamagotchi-style attachment, made of small daily moments
rather than chores. The avatar lives in *your* real streets, so its life
overlaps yours.

- **A face that tells you how it's doing.** A portrait always sits in the
HUD. Its expression and posture show its needs and mood: happy, hungry,
tired, bored. One glance tells you what it needs.
- **Two ten-second choices a day** (optional):
  - *Morning:* "Where shall I have lunch?" You get three real nearby
  places to choose from.
  - *Evening:* "What shall I do tonight?" You get three options matched
  to its hobbies.
  - A choice gives a small boost; skipping is fine, and the avatar
  decides itself. Choices shape its **traits**, for example *foodie*,
  *sporty*, *night owl*, *bookworm*, *explorer*. Traits shift its
  preferences and unlock cosmetics.
- **The diary.** Each day the avatar writes three or four short lines,
built from facts and localised templates:
  > *"Croissant at Gerbeaud again — they know my order now. Rain all
  > afternoon, so I read at the library. Tired, early night."*

  It is shareable as a postcard image. The facts are real: the place it
  visited, the **real local weather**, and its needs. No LLM free text is
  needed.
- **My places (being a regular).** Every real place has a familiarity
level from the avatar's visits: new, then known, then regular, then
favourite.
  - Being a regular at a place gives small perks there (cheaper, better
  mood).
  - If the place is run by a player, the owner sees "14 regulars", which
  ties players to each other.
  - Real-world Landmark offers unlock at "regular" and above.
- **The city passport.** Each city has a sticker book: one stamp per
business category, plus parks, viewpoints and museums the avatar has
visited.
  - Completing a district or a city gives XP, a title and a small coin
  reward.
  - It pulls players to explore their real neighbourhood, and later new
  cities.
- **Neighbours.** Avatars that keep meeting at the same places (same café,
same gym) become *acquaintances*, then *friends*. Friends:
  - wave to each other;
  - show up in each other's diaries ("Met Anna at the gym");
  - can co-own a business.
  - Interaction uses preset greetings only, in line with Safety.
- **Real life rhythm.** Real weather (Open-Meteo, a free API) changes the
routine: rainy days mean indoor hobbies, sunny days mean parks. Real
local time, sunrise, sunset and public holidays are also used. The
avatar is awake when you are.
- **No guilt.** The avatar never dies, gets sick or leaves.
  - Neglect only makes it slower and grumpier: lower wage and XP. It
  recovers within a day of care.
  - It sends at most one notification a day ("I'm starving — pick
  lunch?"), and only if you opt in.
  - After a long absence you get the *While you were away* diary, not a
  punishment.
- **Later, optional: "I'm here too".**
  - If you are physically at a real place (a one-tap, opt-in location
  check, never tracked in the background), your avatar can meet you
  there.
  - You get a bonus stamp, and the Landmark offer unlocks immediately.
  - This is where the game and the real city meet, with no tracking. You can nudge it ("go here
  now") or follow it with "Find me". Only what is near the camera is
  animated. Everywhere else is computed coarsely on the server, once per
  hourly tick.

## Time, inflation and wage growth

- **Day and night are real**: the sun comes from UTC and the location.
Routines follow local time.
- **Real data arrives yearly, with a lag**, but nothing jumps once a year:
  - For each country, keep a current **annual rate**, for example price
  growth of 4.2% and wage growth of 6.1%. Take the latest published
  value, or the IMF forecast for the current year when one exists.
  - Apply it **continuously at every tick**:
  `level(t) = level(t0) · (1 + r)^((t − t0) / 1 year)`.
  - **When new data arrives, only the rate changes, not the level.** If a
  past forecast was wrong, the gap is spread over the next 12 months.
  The result is smooth and never jumps.
  - All values are measured in PPP-adjusted terms, so hyperinflating local
  currencies don't break the game. What matters is the real local price
  level.
- **Effect on play:** savings slowly lose value where prices outpace
wages. That is a natural push to invest in property or a business.

## Real weather

- **Precalculated from open model data, from day one.** There are no
weather API calls and no per-viewer requests. The full pipeline is in
[weather.md](weather.md).
  - A local job pulls the **NOAA GFS** global forecast (public domain,
  0.25°, from AWS Open Data with no key and no rate limit) every 6 hours.
  - It bakes **hourly global weather textures** (cloud, precipitation
  rate and type, temperature, wind, visibility) and serves them as
  static files.
  - Clients download the current and next hour and blend between them by
  the minute. Server cost is the same at any player count.
- **On the map:** rain streaks and wet, glossy roads; snow that slowly
whitens roofs; drifting cloud shadows and overcast light; fog haze; wind
in trees and on water; lightning in storms. Zoomed out it looks like a
stylised radar. The effects run only on screen and scale down on weak
devices.
- **In play:**
  - rain moves avatars indoors (cafés, cinemas, libraries) and heat sends
  them out for ice cream, so weather shifts demand per business category;
  - the diary mentions the weather;
  - storms feed disaster risk and insurance.

## Events: disasters and the news

- **The reality service** turns structured hazard feeds into game events:
  - **floods, quakes, fires and storms**, each with a location, a
  footprint and a severity;
  - each event damages a **share of buildings** in its footprint,
  statistically by severity and distance;
  - damaged buildings lose value and need repairs (a sink).
- **Insurance (v1, optional):**
  - per building;
  - the premium is the expected loss for that location, from historical
  hazard frequency there, plus a margin;
  - insured damage is repaired by the NPC insurer, and uninsured damage is
  the owner's bill;
  - premiums are a sink;
  - disasters stay as rare as in reality, with probabilities from real
  frequencies.
- **Event toasts** link to the real event, so a disaster in the news shows
up in the game the same day.
- **Recommended sources**, structured feeds first and news second:
  - **GDACS** (UN/EU): global alerts for floods, quakes, cyclones,
  volcanoes and droughts, with severity and geometry.
  - **USGS** earthquake GeoJSON feeds, in real time.
  - **NASA EONET** (natural events) and **NASA FIRMS** (active fires).
  - **Copernicus EMS**: mapped flood and fire extents in Europe and
  beyond.
  - **ReliefWeb API** (UN OCHA): disaster reports by country.
  - **GDELT**: a geocoded global news event database updated every 15
  minutes, for the "news agent". An LLM can summarise headlines for
  flavour, but **game effects come only from the structured feeds**, to
  stay reproducible and abuse-proof.
- **Economic data sources:**
  - **World Bank API**: CPI, GDP per capita and PPP conversion factors.
  - **IMF World Economic Outlook**: current-year forecasts, which shorten
  the lag.
  - **ILOSTAT**: wages by occupation (ISCO).
  - **OECD** and **Eurostat** for finer detail where available.
  - A national fallback where city-level data is missing.

## Banks

- NPC banks sit in **real bank buildings** (OSM `amenity=bank`, with their
real shapes). Your avatar visits a branch to open a loan.
- **Deposits** earn the real central-bank rate minus a margin.
- **Mortgages:**
  - up to 70% of property value;
  - interest at the real policy rate plus a spread;
  - hourly payments.
- **Default** leads to repossession and auction, the same mechanism as
tax default.
- Interest is a sink. Player-owned banks are out of scope.

## Taxes, bankruptcy and abandoned property

Property tax applies to value. Sales tax applies to business revenue.
Rates are set by the council, or by the NPC default.

**Lifecycle of unpaid property** (the same path applies to a mortgage
default):

1. **Arrears.** Tax goes unpaid. You get warnings, with a 30-day grace

   period.
2. **Bankrupt.** The building is shown *broken*: the same shape and

   upgrades as the owner left them, but boarded up, faded, with weeds and
    a big **"For sale — cheap"** sign. Anyone can buy it at the **fire-sale
    price**, 40% of market value.
   - The proceeds pay the debts.
   - The rest goes into the owner's **escrow wallet**, which they keep
   forever.
3. **No buyer in 90 days.** The game buys it at the fire-sale price, with

   the proceeds again going to escrow. The building is demolished and
    reset to the NPC pool: its row is deleted, OSM sync resumes, and the
    upgrades are lost.

Broken buildings are visible bargains, a small treasure hunt for active
players, and they keep abandoned property circulating.

**Coming back after months or years:**

- On login you get a **"While you were away"** summary: what was sold or
demolished and at what price, the escrow balance, what you still own,
and where your avatar is.
- Then you choose:
  1. **Carry on.** Escrow is released to your wallet. Your avatar wakes at

     its home if you still have one, and otherwise as homeless in its
      last city.
  2. **Fresh start.**
     - Everything you still own goes back to the pool.
     - Your cash and escrow are given up.
     - You get the standard starter grant and a new first session.
     - This is limited to once per 90 days, so starter grants can't be
     farmed.

## Politics v0

Unchanged from v0.1:

- Membership comes from owning property in the city.
- Councils are elected yearly, on staggered dates by country.
- The council has a few public levers: taxes, zoning, the inactivity
limit N, and budget items.
- A member who misses N consecutive votes is removed.
- An NPC council holds office until the city has enough members.

## Businesses at launch

Every category maps to a real household-spending category and to real
OSM places.

- **Spending:** COICOP, the UN classification of household consumption.
Sources are the World Bank ICP and Eurostat household budget surveys,
with a national fallback.
- **City demand per category** = population × spending per head (at PPP)
× category share.
- **NPC supply is the real places on the map.** Every OSM POI with
matching tags is an NPC-run business in its real building.

| # | Category | COICOP | OSM tags (examples) | Need served |
|---|---|---|---|---|
| 1 | Groceries | 01, 02 | `shop=supermarket, convenience, bakery, butcher, greengrocer` | food |
| 2 | Café & ice cream | 11.1 | `amenity=cafe, ice_cream`, `shop=pastry` | fun, food |
| 3 | Restaurant & fast food | 11.1 | `amenity=restaurant, fast_food` | food, fun |
| 4 | Bar & pub | 02.1, 11.1 | `amenity=bar, pub, biergarten` | fun |
| 5 | Clothing & shoes | 03 | `shop=clothes, shoes` | comfort |
| 6 | Home & hardware | 05 | `shop=hardware, doityourself, furniture` | comfort (home quality) |
| 7 | Pharmacy | 06.1 | `amenity=pharmacy`, `shop=chemist` | rest |
| 8 | Vehicles & fuel | 07 | `shop=car, motorcycle, bicycle`, `amenity=fuel`, `shop=car_repair` | travel speed |
| 9 | Electronics & phones | 08, 09.1 | `shop=electronics, mobile_phone, computer` | fun |
| 10 | Leisure & sport | 09.4 | `leisure=fitness_centre, sports_centre`, `amenity=cinema, theatre` | fun |
| 11 | Books, toys & hobby | 09.5, 09.3 | `shop=books, toys, sports, music` | fun |
| 12 | Personal care | 12.1 | `shop=hairdresser, beauty` | comfort |
| 13 | Hotels & stays | 11.2 | `tourism=hotel, guest_house, hostel` | rest while travelling |

- **Out of the business list:**
  - Housing (04) is rent.
  - Health and education services (06.2–3, 10) are employers, not shops.
  - Finance is the NPC banks.
- **Taking over a real place.** Players can buy an NPC business, or open a
new one in any building zoned for it.
  - When a player takes over a real place, the **real OSM name is dropped**.
  The player picks a name the safe way (see Safety), so no real brand
  or person is impersonated.
  - The real name returns if the place goes back to the pool.

### Running a business: one screen

The owner sets only three things:

| Setting | Options |
|---|---|
| Price level | Budget, standard or premium: 0.8×, 1.0× or 1.3× the local reference price |
| Opening hours | Day, evening or late |
| Staff | 1 up to a cap set by the building's floor area. NPCs, or hired players, at the local wage or more |

The game works out everything else:

- **Quality** comes from staffing per capacity, building condition and
looks upgrades.
- **Customers** are a share of the category's local demand within about
800 m walking distance, against nearby competitors, both NPC and
player. The share is weighted by quality, price and distance.
- **Costs are automatic.** There is no stock management.
  - Stock is a fixed share of revenue per category, from real industry
  margins: for example about 30% for a café and about 75% for
  groceries.
  - Then wages, rent, upkeep and sales tax.
- **The screen** shows today's profit, a 30-day chart and one actionable
hint, such as "Full at lunch — add staff".

## Safety by design

**Abuse should be impossible by construction, not just moderated.**

- **No free-form content in the world:**
  - No user-uploaded images.
  - No free text on the map.
  - Business and avatar names come from a **name builder**: curated,
  localised word lists, for example *[adjective] + [noun] + [category]*
  gives "Sunny Bear Café".
  - Custom display names are optional, pass a blocklist and a classifier
  check, and appear only after approval.
- **No shapes to abuse.**
  - Buildings keep their real OSM footprints, and growth stays inside
  them.
  - Looks come from a fixed palette and preset styles, with automatic
  district colour harmony.
  - Decorations come from a fixed catalogue, with a per-plot limit.
  - So nobody can draw text or symbols with buildings.
- **No violence mechanics.** There is no crime and no PvP damage. The
only destruction comes from real disasters and decay. Interaction
between players is economic and civic only.
- **Communication is structured:**
  - preset reactions and emotes;
  - council proposals are built from levers (tax %, zoning flags, budget
  items), not prose;
  - chat, if added, is per district, filtered, rate-limited, and has a
  report button.
- **Economic abuse:**
  - one account per person: verified email plus device and behaviour
  signals;
  - voting requires 30 days of residency and owned property;
  - player-to-player price bands, as in the spread rules;
  - rate limits on every action;
  - trading for real money is banned in the terms of service and
  detected from transfer patterns.

## Spectator mode (no registration)

- **terrastead.world opens straight into the live map**, at the
visitor's city. The location comes from coarse server-side IP
geolocation, so there is no browser permission prompt. If it is
unknown, the visitor lands in a featured city. There is no sign-up
wall.
- **The landing gate** (first visit only): the live map, dimmed and
slowly orbiting, with the motto **"Play the world."** and two glowing
choices. **I'm a player** lifts the dim and starts spectator mode;
**I'm a business** opens the business page (`business.terrastead.world`,
the front door of the future business portal). Both routes offer
register and sign-in, with one shared account. Signed-in players,
returning players and deep links skip the gate. Details are in
[plan 26](../plans/v1/wip/26-landing-gate.md).
- A **search box** (place and address geocoding) is active for spectators
too. It is powered by **Photon**, an OSM-based geocoder that is
multilingual and fast at autocomplete.
  - **Prototype:** the public komoot instance, through our caching nginx
  proxy and within its fair-use policy.
  - **Before launch:** our own Photon instance. A planet index fits on
  one server.
  - **No Google or Mapbox geocoding:** their terms restrict storing
  results and showing them on other maps.
- You can pan, zoom, rotate and inspect plots and city pages, and watch
the procedural city life. All game controls are visible but greyed out.
**Register** is the only active button, and it opens a short sign-up:
email or OAuth, then profession, then home choice.
- Spectators are served only cached public data: map tiles and
per-city aggregate snapshots from a CDN. A million spectators cost
roughly static-hosting money.

## Languages (from day one)

- **Every UI string goes through translation keys** using ICU
MessageFormat (plurals, genders, number and date formats). There is no
hard-coded text. The locale comes from the browser and can be switched
in settings.
- **Map labels use the vector tiles'** `name:xx` **fields** in the viewer's
language, falling back to the local name.
- Coin amounts, dates and times are formatted per locale.
- **Generated texts**, such as event toasts and news summaries, are
produced in each supported language.
- **Fonts:**
  - the rounded display font for Latin;
  - per-script fallbacks for Cyrillic, Greek, CJK and Arabic;
  - right-to-left layout support planned before an Arabic or Hebrew
  launch.
- **Launch set** (suggested): English, Hungarian, German, Spanish,
French, Portuguese, Japanese.

## Monetization

**Never sell power.** In one shared economy, anything bought with money
that turns into an advantage is felt by every other player.

- **Not done, ever:**
  - selling coins;
  - selling in-game ownership of real places for money;
  - any cash-out.
  - Coins have no monetary value and cannot be traded for money; the
  terms of service say so.
- **Citizen+ subscription** (about €4–6 a month). It buys comfort and
looks:
  - extra building styles and decorations from the safe catalogue;
  - avatar outfits;
  - longer history charts;
  - rental-map alerts and push notifications;
  - seasonal collections tied to real holidays in each country.
- **Cosmetics shop:** one-off purchases from the same curated catalogue.
- **Landmarks (B2B).** Real businesses claim and verify their place: real
name and sign, opening hours, real-world offers, and stats. The place
is protected from player takeover. Details are in
[business-landmarks.md](business-landmarks.md).
- **Later:**
  - sponsored, clearly labelled city events from tourism boards and
  cities;
  - education licences for schools, since councils, taxes and the
  economy make a civics and economics sandbox.
- **Web first.** Payments go through a payment provider such as Stripe on
the web. App stores take 15–30% and add rules about virtual currency.
- **Costs stay low by design.** Spectators get cached data only, and
untouched NPC plots cost nothing, so a small paying share can carry the
game.

## Architecture (services)

- **Game engine**: authoritative state (accounts, plots, ownership,
money) and the hourly economic tick.
- **Plot registry**: a one-off OSM import with stable ids, served as our
own vector tiles, plus controlled re-sync.
- **Reality service**: ingests datasets and hazard feeds, and outputs
*versioned reality snapshots*: per-country and per-city rates and price
levels with effective dates, plus a queue of game events. The engine only
reads snapshots and never calls external sources.
- **News agent**: daily. It feeds candidate events and flavour text into
the reality service.
- **Client**: today's renderer and HUD.

## Out of scope for now

City-issued currencies, real-money trading, stocks, player-owned banks,
crime, custom building editors and live traffic data.

## Build order

1. i18n plumbing in the current client: move every string to keys, and

   show localised map labels. Spectator mode as the default
    unregistered state.
2. Accounts, the plot registry and server-authoritative ownership.
3. The NPC market, PPP prices and professions with wages: the first real

   economy.
4. Housing (homeless, rent, own, landlord), taxes and repossession.
5. Avatars: routines, commuting, travel and "Find me". Real day and night.

   Then the bond: the portrait with its mood, two daily choices, the
    diary, My places and real weather. The passport and neighbours come
    next.
6. The reality service: rates, then hazard events.
7. Banks, councils and elections.

## Open questions

