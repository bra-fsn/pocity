# Garage experiment: vehicles, fuel and petrol stations

Research item 7 (`docs/explanation/research/2026-12-engagement-and-arc.md` §5):
cars as garage items, fuel as an automatic cost line, petrol stations as
player businesses. The question: does it add fun, or is it a burden?
Nothing here touches the game. Everything lives in this folder and only reads
`/js/city/source.js` (terrain tiles) from the client.

## Try it

- Demo: <http://localhost:8091/experiments/garage/> (dev edge). Two tabs:
  **Commute month** (pick an avatar and a vehicle, 30 simulated days: wallet
  curve, time saved, fuel stops on a map, the "is it worth it" table, the diary)
  and **Petrol station** (pick one of 234 real stations, set a price, see
  customers, profit, the price curve and rivals within 700 m).
- Tests: `node --test web/experiments/garage/model.test.mjs` (15 tests, Node 18+).
- Tables quoted below: `node web/experiments/garage/tools/numbers.mjs`.
- Rebuild the map extract (needs the dev edge's `/vt/`):
  `node web/experiments/garage/tools/build-extract.mjs`.
- Screenshots: `shots/commute-month.jpg`, `shots/petrol-station.jpg`.

Files: `model.js` (pure model, no DOM), `profiles.js` (four Budapest avatars),
`fuel-extract.json` (169 KB: 234 `amenity=fuel` POIs with nearest street and
road class, 560 charge points, the primary/trunk/motorway skeleton), `index.html`
and `demo.js`, `tools/`.

## Design

**Money.** 1 coin = 1 PPP dollar. A real USD price becomes coins as
`usd / price_level_ratio * city.price_index` (HU ratio 0.53 from the reality
snapshot in `docs/reference/contracts/config.md`; the same rule the plot, rent
and wage formulas use through `gdp_pc_ppp`). Fuel and cars are world-market
goods, so they are dear in coins where wages are low: a litre of petrol is
2.92 coins in Hungary, 2.50 in Germany, 0.82 in the US, 4.80 in India.

**Vehicles.** Eight classes, no brands (table below), plus walking and transit
as baselines. Each has price, real-world consumption (city and arterial),
tank or battery, speed in town and on arterials, parking overhead, fixed cost
per year (insurance, tax, service), wear per km, depreciation, mass and
drivetrain efficiency (for the hill term).

**Trips.** A leg has a real route length (great circle times a per-mode
circuity of 1.2 to 1.35), a share on arterials, and metres of climb and drop
(from the game's terrain tiles, plus 3 to 12 m/km of rolling streets).
- Time: city and arterial speeds, rush hour factor 0.82 on the morning and
  evening legs, a hill penalty for muscle bikes, fixed overhead per leg.
- Energy: base city or arterial consumption; +1 % per km/h under 30 km/h
  (stop and go); an aero term on arterials normalised at 80 km/h; climbing as
  `m*g*h / drivetrain efficiency`, with 45 % (hybrid) or 70 % (EV) returned on
  descents. 150 m of climb costs a petrol car about 0.3 l.
- Rain days (18 %): bikes, scooters and motorbikes stay home and the avatar
  takes transit.

**Fuel, automatic.** The tank drops per trip. Under 25 % (or less than 1.2x
the next leg) the avatar refuels before the leg at the cheapest open station
within a 6 km detour on its way, scored by price times litres plus the time
detour. It pays that station's price, loses the detour time (+6 min, +25 min
for public EV charging), and the diary says so. It never spends the next
day's rent and food. If the wallet cannot cover a minimum fill the avatar
walks or takes transit that leg (fare 2.4 coins without a pass) and the
diary says so; the vehicle stays where it is. No stranding. EVs charge at home
overnight at the home tariff (switch off to force public charge points).

**Station economics.** Wholesale cost is 93 % of the street price (taxes
included); the player price is limited to 93 to 115 % of street price. Demand
comes from traffic: daily vehicles by road class (motorway 50k, primary 22k,
secondary 11k, tertiary 6k, minor 2.5k) times 1.25 % who fill up on that trip.
The pool at each station is shared with every station within 700 m by a logit
on relative price (1 % dearer than a rival 100 m away loses about 13 % of the
pair's customers) and distance, with an "fill up elsewhere on my route" option
1.2 km off at street price, so even a lone station faces a brake on price.
Closed hours (65 % of stations are open 05 to 23, the rest 24 h), weekday
shape (Friday +15 %, Sunday -15 %), Poisson daily noise. Costs follow
`config/economy.yaml`: a 600 m2 commercial plot (3.06 M coins), rent forgone
at 5.5 %/yr, upkeep 1 %, property tax 0.6 %, staff 1.2 per open hour at 12
coins/h, sales tax 8 %. A shop adds 1.1 coins of margin per customer.

**Diary.** `diaryLine()`: "Drove to work in 14 min, filled up at the Shell on
Váci út for 117 coins"; fallbacks read "Took the tram home in 52 min (couldn't
afford fuel, fare 2.4 coins)". English only here; the game needs ids and the
locale files.

## Numbers and sources

Rounded real-world averages, written from memory of public sources and **not
re-fetched while building this** (the experiment ran offline from sources).
Treat them as plausible order of magnitude and re-check before balancing.

| Class | Price USD | l or kWh/100 km, city / arterial | Tank | Range | Fixed USD/yr | Speed km/h town / arterial | Dep. /yr |
|---|---|---|---|---|---|---|---|
| Bike | 450 | 0 | n/a | n/a | 40 | 15 / 15 | 12 % |
| E-bike | 1,900 | 0.8 / 0.9 kWh | 0.5 kWh | 60 km | 80 | 21 / 21 | 15 % |
| Scooter 125 | 2,800 | 2.3 / 3.0 | 6 l | 233 km | 270 | 28 / 55 | 13 % |
| Motorbike 650 | 8,000 | 5.0 / 4.6 | 15 l | 310 km | 630 | 30 / 85 | 10 % |
| Small petrol car | 17,500 | 7.0 / 5.4 | 40 l | 629 km | 760 | 25 / 70 | 12 % |
| Compact diesel | 24,000 | 6.2 / 4.9 | 50 l | 880 km | 900 | 25 / 70 | 13 % |
| Hybrid | 27,000 | 4.2 / 5.2 | 40 l | 870 km | 850 | 25 / 70 | 11 % |
| EV | 36,000 | 14.5 / 19.5 kWh | 55 kWh | 333 km | 650 | 25 / 70 | 15 % |

Hungary in coins (price index 1): bike 849, e-bike 3,585, scooter 5,283,
motorbike 15,094, petrol car 33,019, diesel 45,283, hybrid 50,943, EV 67,925.
Petrol 2.92, diesel 3.02 coins/l; home kWh 0.19, public kWh 0.79. A clerk
(ISCO group 4, 16 coins/h, `config.md` snapshot) nets 42 coins/day after a
60 m2 rent and food (`config/BALANCE.md`), so a petrol car is 784 days of net
pay: the same "a car is about a year of wages" as the real country.

Where the figures come from (all approximate; verify before use):
- Consumption: EEA CO2 monitoring of new cars (WLTP) plus the ICCT and
  Fraunhofer/ICCT real-world gap reports (real use is roughly 20 to 40 % over
  the label), Spritmonitor.de owner logs, US EPA fueleconomy.gov for EVs
  (about 17 to 20 kWh/100 km real), manufacturer data for scooters and 650 cc
  bikes.
- Prices: typical EU new-car list prices for small, compact-diesel, hybrid and
  EV classes; ADAC and Hungarian insurer ranges for insurance, tax and service.
- Fuel and power: GlobalPetrolPrices / EU Weekly Oil Bulletin pump prices and
  Eurostat electricity prices, 2025. HU residential tariff is regulated and low.
- Price levels: the World Bank ICP price level ratio, with HU 0.53 taken from
  `config.md`. Monaco is approximated by France.
- Traffic: city traffic counts for Budapest arterials (20 to 40 thousand a
  day); share of vehicles filling up calibrated so the average station sells
  2.6 million litres a year, close to the EU average.
- Value of time: 50 % of the wage for commuting, the convention in the UK DfT
  and EU transport appraisal handbooks. Stations: retail margin about 7 % of the
  pump price, typical for EU retailers.
- Transit: Budapest monthly pass about 26 USD, single ticket 1.25 USD.

## Results (Hungary, 30 days, same weather for every row)

Classic commute (Kispest to Váci út, 9.6 km straight, clerk, net pay 42/day):

| Option | Price | Cost/day | Fuel/mo | Min/day | Saved | Stops | Break-even value of time |
|---|---|---|---|---|---|---|---|
| Transit (pass) | | 1.6 | | 91 | | | baseline |
| Bike | 849 | 1.4 | 0 | 103 | -12 | 0 | never |
| E-bike | 3,585 | 2.9 | 1 | 76 | 15 | 0 | 31 % of wage |
| Scooter | 5,283 | 5.9 | 40 | 56 | 35 | 3 | 45 % |
| Motorbike | 15,094 | 11.8 | 84 | 51 | 40 | 3 | 95 % |
| Petrol car | 33,019 | 19.6 | 140 | 59 | 32 | 2 | 213 % |
| Diesel | 45,283 | 24.3 | 129 | 59 | 32 | 1 | 267 % |
| Hybrid | 50,943 | 22.3 | 92 | 59 | 32 | 1 | 244 % |
| EV (home charger) | 67,925 | 26.8 | 21 | 59 | 32 | 0 | 295 % |

Cost per day includes depreciation (5-year declining balance). The
petrol-car month: fuel 140, wear 75, insurance and service 118, depreciation
256 (total 589 = 21 % of the 2,816 wages); fuel alone is 5 %. 661 km, 2 stops,
average fill 86 coins. Other profiles: short hop (1.6 km) favours the bike and
e-bike only; hills (260 m to 103 m) make the e-bike best and the scooter
close; the long commute (11 km, 55 % arterial) makes scooter (39 %) and
motorbike (81 %) viable.

What-ifs on the classic commute: fuel price x2 raises petrol fuel cost
140 to 280/month (cost/day 19.6 to 24.3), the EV is unaffected. EV with only
public charging: 60/month instead of 21. An avatar in deficit (7 coins/h, rent
45, food 18) spends 41 of 60 legs without the vehicle and 15 of them are "can't
afford fuel"; that is the only way fuel stops anyone.

Stations (price at street price, 28 days, all 234 stations):

| Road | n | Customers/day | Operating/month | After plot cost | Profitable after plot | Best price |
|---|---|---|---|---|---|---|
| Motorway | 4 | 447 | 87,027 | 70,351 | 100 % | 102 % |
| Primary | 57 | 190 | 31,994 | 15,319 | 95 % | 105 % |
| Secondary | 49 | 99 | 12,746 | -3,930 | 6 % | 106 % |
| Tertiary | 37 | 66 | 6,102 | -10,574 | 8 % | 106 % |
| Minor | 39 | 52 | 3,196 | -13,480 | 13 % | 105 % |
| Service | 48 | 49 | 2,744 | -13,931 | 13 % | 105 % |

Example, M.Petrol on Könyves Kálmán körút (primary, 3 rivals within 700 m):
235 customers a day, 7,900 litres, pump 2.96 against cost 2.75, 44,945 coins
operating profit a month, 27,078 after plot cost, plot value 3.06 M, payback 5.7
years. Pricing at 97 % gives 310 customers and 33k; 100 % gives 235 and 41k;
104 % gives 153 and 40k; 112 % gives 58 and 22k. A Shell 73 m away that
undercuts to 95 % takes you from 213 to 168 customers a day. Sales tax at the
generic 8 % of revenue instead of 8 % of margin gives a median operating
profit of -7.2k a month: every station would lose money.

Whole Budapest, if all 234 stations were player-run at street price: 24,261
customers and 820k litres a day; revenue 2.43 M coins/day, of which 2.26 M
goes to wholesale (burned) and 170k is margin.

## Findings

**Vehicles: yes, a real decision.** The ladder is bike, e-bike, scooter,
motorbike, car, and where you live and work moves the answer: a short hop
favours bike and e-bike, a hilly route favours the e-bike, a long arterial
commute makes the scooter pay. Prices set a progression of goals (849 coins is
affordable from the 1,200-coin starter grant; 33,000 is two years of net pay).
**Cars never pay for themselves** at the conventional 50 % of wage for time:
they need time to be worth 165 to 300 % of the wage. In real Budapest cars win
on comfort, carrying things and status, and the model has none of those. If
the car is meant to feel worthwhile, the game must give saved minutes a value
(for example more routine slots, a rest bonus, a comfort mood); otherwise the
car is a pure status purchase, which is also a legitimate sink.

**Fuel as a decision: weak.** At HU prices fuel is 5 % of a clerk's wage;
depreciation and fixed costs are three times larger. Doubling fuel prices
adds 4.7 coins/day to a car that already costs 19.6. Where it matters: EV vs
ICE (21 vs 140 coins a month, but the EV purchase price swallows the saving
for years), a home charger (public-only charging triples EV fuel), and
distance (the long commute spends about 15 % more than the classic). It is not friction: 0 to 4 stops a
month for cars. The only noisy vehicle is the scooter (6 l tank, 3 to 4 stops a
month), and EV public charging (25 minute stops). Stopping events are rare
enough that the diary line is flavour rather than a chore. Range anxiety does
not appear and should not be built. The "broke avatar walks" fallback works,
reads well in the diary, and triggers only for avatars already in deficit.

**Stations: a good business, if the map decides.** Profit depends on road
class first, price second, rivals third. Primary and motorway stations
(about a quarter of all) cover their plot; side-street stations do not (6 to
13 %). That is real-estate-driven business with a live pricing decision: the
price curve has a clear peak at 101 to 106 % of street price, rivals within 700 m
punish a premium, and a price war is possible. The band (93 to 115 %) and the
wholesale floor stop the exploit of selling below cost. A 3 M coin plot makes
this a late-game purchase, in line with the arc.

**Coin economy: vehicles are a strong sink, stations a small faucet.**
- A car owner on the classic commute destroys about 589 coins a month (21 % of
  wages) in running costs and depreciation, plus the upfront price (33k) and
  the resale friction (npc buy back 0.85 of depreciated value: about 14k lost
  over 3 years). At NPC stations every fuel coin is destroyed; at a player
  station 93 % is destroyed (wholesale) and 7 % moves to the owner.
- NPC drivers at a player station are a faucet, as in the design: revenue is
  minted, wholesale is burned. The busiest primary station creates about
  45k coins a month (about 16 clerks' wages); the whole city at 100 % player
  ownership would mint 170k a day against 103 M coins/day of household
  consumption (61 x 1.686 M), so 0.16 %. Negligible, but note that one good
  station mints far more than one avatar earns, so cap and price it.
- Generic business formulas break fuel. `base_ticket` 25 and 0.02 customers per
  m2 per hour for `vehicles` gives a 600 m2 forecourt 12 visits an hour; a real
  one serves 10 to 25 an hour at 90+ coins a fill. Sales tax on revenue (8 %)
  exceeds the 7 % margin and bankrupts every station.

## Recommendation

Keep:
1. **Vehicle garage with the ladder** (bike, e-bike, scooter, motorbike, car,
   hybrid, EV) as inventory items; it creates goals and reasons to care about
   commute distance. Start with the cheap end and add cars after plan 37's
   trips exist. Give saved time a game value or accept cars as status items.
2. **Fuel as an automatic cost line**, as designed, with the automatic
   nearest-open-station refuel at that station's price, and the "no money, so
   transit today" fallback with a diary line.
3. **Player petrol stations**, as a late-game business with traffic-driven
   demand and a price band.

Drop or avoid: range anxiety, stranding, empty-tank events, refuelling
minigames, per-trip fuel confirmation. Fuel alone is too small to carry a
decision, so do not advertise it as the main system; the fixed costs and the
purchase carry it. Treat EV public charging (25 minute stops) as optional
flavour.

Do not ship unchanged: a station on the generic business formulas (needs its
own `fuel` category), 8 % sales tax on revenue for fuel.

## What integration would take

Rough size: M (about 2 plans), after plan 37 (living city, bikes and
trips) and 36 (transit):
- **Config.** `config/vehicles.yaml` (the catalogue above); fuel and power
  prices per country as new reality-snapshot fields (`fuel_price_usd_l`,
  `diesel_price_usd_l`, `kwh_home_usd`, `kwh_public_usd`, transit pass and fare;
  plan 07 reality service, refreshed yearly like `ppp_factor`); a `fuel`
  category in `config/businesses.yaml` with `demand: traffic` (AADT by road
  class, `p_stop`, elasticity, price band, wholesale mult), staff and hours;
  a `vehicles` entry in `economy.yaml`'s `npc_market` for buy-back; the
  fuel category exempt from revenue-based sales tax (margin only).
- **Registry (plan 05).** Keep `amenity=fuel` and `charging_station` POIs (already
  category `vehicles`) and add `road_class` and `street` per station, as
  `tools/build-extract.mjs` derives them (highest class within 40 m).
- **Tables.** `game.vehicles` (avatar_id, class, bought_at, price_paid, tank,
  odometer, colour, active), `game.fuel_price` (business_id, price_mult,
  updated_at), diary facts `drive`, `refuel` and `fuel_fallback`,
  `city_state.fuel_index` if fuel prices follow a feed.
- **Tick stages.** A daily `vehicle_upkeep` stage next to `tax` (fixed cost and
  depreciation, burned); in `routine_spending`/`travel`, pick the mode per leg
  (best owned vehicle, rain and tank checks, fallback), charge fuel per item
  through `CityCtx::charge`, add the detour time; in `business`, the fuel
  category's demand from traffic and rivals, NPC revenue minted, wholesale
  burned. Reuse `economy::demand::allocate` with the logit weights above.
- **API.** `GET /api/v1/garage`, `POST /api/v1/garage/buy`,
  `POST /api/v1/garage/sell`, `PUT /api/v1/garage/active`;
  `PUT /api/v1/businesses/{id}/fuel-price` (inside the band) and
  `GET /api/v1/businesses/{id}/fuel-report` next to the existing business
  settings and report routes.
- **Client.** A garage panel (purchase, "is it worth it" table from this demo),
  business portal price slider and curve, trip layer shows the owned vehicle
  (plan 37), diary strings in `web/locales`.

## Limits

- Hungary only; every number is rounded and unverified (see Numbers and
  sources). Walking and transit use the same straight-line geometry; no routing.
- Time has no value in the game today, so the "worth it" verdict uses a
  wage-based proxy. The key open question is what saved minutes should buy.
- Traffic is a class average, not a count per street; real stations also sell
  shop goods, car washes and LPG. All charge points are treated as 24 h and
  open to everyone; EV charging prices and availability are crude.
- No resale or loan flow is simulated (the bank has mortgages; a car loan would
  fit). The avatar always has one vehicle and one shop and one park.
