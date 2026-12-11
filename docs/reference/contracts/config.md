# Contract: configuration bundle (rules as data)

Everything a game designer may tune is here, not in code. The source is
YAML in `config/` (T03). `configctl` (T04) validates it, compiles every
formula, and publishes it to NATS KV (`config/bundle`, see
[events.md](events.md)). Services hot-swap to a new bundle.

## Coin scale

**1 coin ≈ 1 PPP international dollar** (World Bank, constant prices of
the reality data's base year). Real prices and wages convert to coins
without any other factor. Internally everything is centi-coins (×100).
YAML amounts are written in **coins** (decimals allowed) and converted to
centi-coins when loaded.

## Files and the bundle

`config/*.yaml` is merged into one bundle object: the file name without
`.yaml` is the top-level key. Each file starts with `version: <int>`, which is informational only.
The **bundle version** is the currently published KV version + 1:
`configctl publish` assigns it. The
bundle also has `effective_at` (RFC 3339, default now). JSON Schemas live
in `config/schema/<file>.schema.json`, and unknown keys are rejected.

| File | Top-level key | Contents |
|---|---|---|
| `economy.yaml` | `economy` | starter grant, plot value and rent formulas, NPC market spreads, P2P band, transfer tax, default taxes, upkeep, bankruptcy timings |
| `professions.yaml` | `professions` | profession list: ISCO, education, workplaces, training |
| `needs.yaml` | `needs` | decay, restore, productivity, mood rules |
| `businesses.yaml` | `businesses` | categories, OSM tag mapping, demand and attractiveness formulas, NPC filler |
| `housing.yaml` | `housing` | homeless penalties, rental rules, vacancy |
| `bank.yaml` | `bank` | mortgage and deposit rules |
| `hazards.yaml` | `hazards` | damage model, insurance |
| `travel.yaml` | `travel` | speed-up and modes |
| `bond.yaml` | `bond` | familiarity thresholds and perks, passport, friendships, daily choices |
| `civic.yaml` | `civic` | council size, election calendar, lever bounds, proposals |
| `routine.yaml` | `routine` | the daily schedule template (local hours) and the weather effects on activities |
| `names.yaml` | `names` | the name builder: word lists per locale |
| `features.yaml` | `features` | feature flags, rate limits |
| `rules.yaml` | `rules` | world rules shared with the client: `max_build_slope_deg` (8) |

## Formulas (CEL)

Any value whose key ends in `_expr` is a **CEL expression** (Common
Expression Language). It is evaluated by `terra-core::cel` with the
`cel-interpreter` crate. Every expression must:
- return a `double` (or `bool` for `*_when_expr`);
- use only the variables documented for that key;
- compile at publish time, or the publish fails.

**Custom functions** that must be registered: `min(a,b)`, `max(a,b)`,
`clamp(x,lo,hi)`, `exp(x)`, `ln(x)`, `pow(x,y)`, `sqrt(x)`, `abs(x)`, `floor(x)`.

**Variable objects** (all numbers are doubles; money is in **coins**
inside CEL, converted at the boundary):

| Variable | Fields |
|---|---|
| `plot` | `area_m2`, `height_m`, `levels`, `kind` (string), `condition`, `damage`, `floors_added`, `quality_level`, `slope_deg`, `distance_to_center_km` |
| `city` | `population`, `members`, `price_index`, `wage_index`, `vacancy_rate`, `size_factor` (= `ln(1+population/10000)`), `property_tax_rate`, `sales_tax_rate` |
| `reality` | the reality snapshot fields below |
| `category` | the fields of the business category entry, plus `id` |
| `business` | `quality`, `price_mult`, `staff`, `capacity`, `distance_m`, `is_npc` (bool), `regular_share` |
| `avatar` | `needs.food`, `needs.rest`, `needs.fun`, `traits.<name>`, `seniority_mult`, `housing` (string), `budget_left` |
| `weather` | `cloud` (0..1), `precip_mm_h`, `type` (0 none, 1 rain, 2 snow, 3 ice), `temp_c`, `wind_ms`, `thunder` (0..1) |
| `hour` | `local` (0..23), `weekday` (1..7, Monday=1), `is_holiday` (bool) |
| `hazard` | `severity` (0..1), `distance_km`, `kind` (string) |

## Reality snapshot (`game.reality_snapshots.data`, written by T07)

```json
{
  "data_year": 2025,
  "ppp_factor": 197.3,               // LCU per international $
  "price_level_ratio": 0.53,         // PPP / market exchange rate
  "cpi_rate": 0.042,                 // annual, used for price_index growth
  "wage_growth_rate": 0.061,         // annual, used for wage_index growth
  "gdp_pc_ppp": 45200.0,
  "consumption_pc_ppp_per_day": 61.0,   // household final consumption per head per day (PPP $)
  "policy_rate": 0.065,
  "min_wage_ppp_per_hour": 7.1,
  "wages_ppp_per_hour": { "1": 38.0, "2": 31.0, "3": 22.0, "4": 16.0, "5": 12.0, "6": 10.0, "7": 14.0, "8": 13.0, "9": 9.0 },  // by ISCO major group
  "coicop_shares": { "01": 0.17, "02": 0.05, "03": 0.04, "04": 0.22, "05": 0.05, "06": 0.04, "07": 0.13, "08": 0.03, "09": 0.08, "10": 0.01, "11": 0.08, "12": 0.10 },
  "hazard_rates": { "flood": 0.004, "earthquake": 0.001, "fire": 0.002, "storm": 0.003 },  // annual damaging-event probability per building, country baseline
  "sources": { "ppp_factor": "worldbank:PA.NUS.PPP:2025", "...": "..." },
  "fallbacks": ["wages_ppp_per_hour"]   // fields filled from a regional/default fallback
}
```

## Required keys (excerpt; T03 writes the full files, T04 types them)

```yaml
# economy.yaml
version: 1
starter_grant: 1000                         # coins
plot_value_per_m2_expr: "reality.gdp_pc_ppp * 0.12 * (0.7 + 0.3 * city.size_factor / 5.0) * city.price_index"
plot_value_expr: >
  plot_value_per_m2 * plot.area_m2 * max(1.0, plot.levels) * kind_mult
  * (0.5 + 0.5 * plot.condition) * (1.0 - 0.8 * plot.damage) * (1.0 + 0.1 * plot.floors_added)
kind_mult: { residential: 1.0, commercial: 1.4, mixed: 1.25, civic: 0.0, industrial: 0.6, other: 0.8 }
rent_yield_per_year: 0.055                  # rent_per_day = value * yield / 365
npc_market: { sell_at: 1.0, buy_back_at: 0.85, quick_resale_days: 30, quick_resale_buy_back_at: 0.75 }
p2p_band: 0.5                               # ask within ±50% of value
transfer_tax: 0.02
default_taxes: { property_rate_per_year: 0.006, sales_rate: 0.08 }
upkeep_per_year_of_value: 0.01
condition_decay_per_day: 0.0015
bankruptcy: { grace_days: 30, fire_sale_ratio: 0.4, reset_after_days: 90, fresh_start_cooldown_days: 90 }
npc_owner_shares: { resident: 0.6, company: 0.3, municipality: 0.1 }
styles: [classic, pastel, modern, brick, timber, mediterranean]   # building style preset ids (client maps ids → palettes)
upgrade: { condition_cost_ratio: 0.3, floor_cost_mult: 1.2, default_floor_cap: 3 }

# professions.yaml
version: 1
seniority: { junior: { mult: 0.8, hours: 0 }, regular: { mult: 1.0, hours: 160 }, senior: { mult: 1.3, hours: 800 } }
training: { fee_coins_per_day: 8, part_time_wage_mult: 0.5 }
list:
  - { id: barista, isco: "5131", major: "5", education: none, workplaces: [cafe], training_days: 2 }
  - { id: nurse, isco: "2221", major: "2", education: degree, workplaces: [hospital, clinic], training_days: 14 }
  # … all professions from domain.md
work_hours: { start: 9, end: 17, days: [1,2,3,4,5] }   # default; shift workers follow their workplace's hours

# needs.yaml
version: 1
decay_per_hour: { food: 4.0, rest: 2.5, fun: 2.0 }
sleep: { hours: [23, 7], rest_per_hour: { owner: 12.0, renter: 12.0, homeless: 6.0 } }
productivity_expr: "0.4 + 0.6 * (avatar.needs.food * 0.4 + avatar.needs.rest * 0.4 + avatar.needs.fun * 0.2) / 100.0"
mood_rules:                                  # first match wins
  - { mood: hungry,  when_expr: "avatar.needs.food < 25.0" }
  - { mood: tired,   when_expr: "avatar.needs.rest < 25.0" }
  - { mood: bored,   when_expr: "avatar.needs.fun < 25.0" }
  - { mood: grumpy,  when_expr: "(avatar.needs.food < 40.0 ? 1.0 : 0.0) + (avatar.needs.rest < 40.0 ? 1.0 : 0.0) + (avatar.needs.fun < 40.0 ? 1.0 : 0.0) >= 2.0" }
  - { mood: happy,   when_expr: "min(avatar.needs.food, min(avatar.needs.rest, avatar.needs.fun)) > 70.0" }
  - { mood: content, when_expr: "true" }
soup_kitchen: { food_restore: 25.0 }         # free fallback when broke

# businesses.yaml
version: 1
price_levels: { budget: 0.8, standard: 1.0, premium: 1.3 }
hours: { day: [8, 17], evening: [11, 22], late: [16, 2] }
staff_cap_per_m2: 0.02
staff_wage_profession_fallback: shop_assistant
categories:
  cafe:
    coicop: "11"
    need: { fun: 10.0, food: 15.0 }
    base_ticket: 6.0                         # coins per customer at standard price
    stock_ratio: 0.30
    capacity_per_m2_per_hour: 0.08
    osm: { amenity: [cafe, ice_cream], shop: [pastry, coffee] }
    hour_profile: [0,0,0,0,0,0,0.3,0.8,1,0.9,0.8,0.9,1,0.9,0.7,0.8,0.8,0.6,0.4,0.3,0.2,0.1,0,0]
  # … all 13 categories from domain.md, with osm mappings identical to web/js/city/poi-categories.js
demand_customers_per_hour_expr: >
  city.population * reality.consumption_pc_ppp_per_day * share * hour_profile * weather_factor / 16.0 / category.base_ticket
attractiveness_expr: "pow(business.quality, 1.5) / pow(business.price_mult, 2.0) * exp(-business.distance_m / 800.0) * (1.0 + 0.3 * business.regular_share)"
quality_expr: "clamp(0.3 + 0.5 * min(1.0, business.staff / max(1.0, business.capacity / 20.0)) + 0.2 * plot.condition, 0.0, 1.0)"
npc_filler: { slack: 0.10, npc_quality: 0.5 }
# weather_factor is NOT a formula: each category has an optional
#   weather_mult: { rain: 1.25, snow: 1.1, hot: 1.3, cold: 0.9 }   (missing = 1.0)
# and code multiplies the applicable ones. The conditions are fixed here:
#   rain = type==1 && precip_mm_h > 0.5; snow = type==2 && precip_mm_h > 0.2;
#   hot = temp_c > 26; cold = temp_c < 0.
# Example values: cafe {rain:1.25, hot:1.3}, leisure {rain:1.2}, hobby {rain:1.2},
#   clothing {rain:0.85}, vehicles {snow:0.7}, bar {hot:1.2, cold:0.9}.
hints:                                        # first match wins; key is an i18n key
  - { key: "biz.hint.full_add_staff", when_expr: "business.capacity > 0.0 && business.staff < 3.0" }

# housing.yaml
version: 1
homeless: { can_run_business: false, productivity_mult: 0.9 }
vacancy: { base_rate: 0.05, npc_tenant_fill_expr: "clamp(0.15 * pow(market_rent / max(1.0, asked_rent), 3.0), 0.0, 0.6)" }

# bank.yaml
version: 1
mortgage: { ltv: 0.7, apr_expr: "reality.policy_rate + 0.03", term_days: 3650, default_after_missed_days: 30 }
deposit: { apr_expr: "max(0.0, reality.policy_rate - 0.01)" }

# hazards.yaml
version: 1
radius_km: { earthquake: 60.0, flood: 15.0, fire: 8.0, storm: 40.0, volcano: 20.0, drought: 0.0 }
damage_probability_expr: "clamp(hazard.severity * exp(-hazard.distance_km / radius), 0.0, 0.9)"
damage_amount_expr: "clamp(0.1 + 0.6 * hazard.severity, 0.05, 0.9)"
insurance: { premium_per_year_expr: "value * expected_rate * 0.3 * 1.3", repair_cost_ratio: 0.6 }

# travel.yaml
version: 1
speedup: 24.0
modes:
  walk:   { kmh: 5.0,   fare_base: 0.0,  fare_per_km: 0.0 }
  bus:    { kmh: 60.0,  fare_base: 2.0,  fare_per_km: 0.08 }
  train:  { kmh: 120.0, fare_base: 5.0,  fare_per_km: 0.10 }
  flight: { kmh: 700.0, fare_base: 60.0, fare_per_km: 0.12, min_km: 300.0 }

# bond.yaml
version: 1
familiarity_thresholds: { known: 3, regular: 10, favourite: 25 }
regular_perks: { price_mult: 0.95, fun_bonus: 5.0 }
choices: { options: 3, morning_hour: 7, evening_hour: 17, boost: { food: 10.0, fun: 10.0 }, trait_step: 0.05 }
passport: { stamps: [groceries, cafe, restaurant, bar, clothing, home, pharmacy, vehicles, electronics, leisure, hobby, personal_care, hotel, park, museum, library, place_of_worship, viewpoint], city_complete_reward: 500 }
friendship: { meet_radius_m: 30.0, levels: [3, 10] }
nudges_per_day: 3
trait_affinity: { cafe: social, restaurant: foodie, bar: night_owl, leisure: sporty, hobby: bookworm, hotel: explorer, groceries: homebody }

# civic.yaml
version: 1
council_size_expr: "clamp(floor(city.members / 20.0), 3.0, 15.0)"   # floor() also registered
min_members_for_player_council: 3
election: { notice_days: 14, candidacy_days: 7, voting_days: 3, residency_days_to_vote: 30, calendar: { HU: { month: 10, day: 1 }, default: { month: 11, day: 1 } } }
proposal: { duration_days: 3, pass_ratio: 0.5 }
levers:
  property_tax_rate: { min: 0.0, max: 0.03 }
  sales_tax_rate:    { min: 0.0, max: 0.25 }
  inactivity_n:      { min: 2, max: 20, default: 5 }
  budget:            { items: [parks, roads, buses], sum: 1.0 }
  zoning:            { categories_from: businesses.categories }

# routine.yaml
version: 1
weekday: [ {from: 7, kind: breakfast}, {from: 9, kind: work}, {from: 12, kind: lunch}, {from: 13, kind: work}, {from: 17, kind: hobby}, {from: 20, kind: dinner}, {from: 23, kind: sleep} ]
weekend: [ {from: 9, kind: breakfast}, {from: 11, kind: hobby}, {from: 13, kind: lunch}, {from: 15, kind: shopping}, {from: 19, kind: dinner}, {from: 23, kind: sleep} ]
hobby_places: { sport: [leisure], reading: [hobby, library], cinema: [leisure], music: [bar, leisure], food: [restaurant, cafe], nature: [park], shopping: [clothing, electronics, home], nightlife: [bar], culture: [museum, leisure] }
indoor_when_expr: "weather.precip_mm_h > 0.5 || weather.temp_c < -5.0 || weather.thunder > 0.5"

# names.yaml   (no free text anywhere — names are combinations of these ids)
version: 1
display: { pattern: [adj, noun] }
business: { pattern: [adj, noun, category] }
words:
  en: { adj: { sunny: Sunny, brave: Brave, quiet: Quiet }, noun: { bear: Bear, river: River, maple: Maple } }
  hu: { adj: { sunny: Napos, brave: Bátor, quiet: Csendes }, noun: { bear: Medve, river: Folyó, maple: Juhar } }
  # ≥ 80 adjectives and ≥ 80 nouns per locale, family-friendly, reviewed

# features.yaml
version: 1
flags: { banks: true, civic: true, hazards: true, weather_demand: true, friendships: true }
rate_limits: { mutate_per_s: 2, mutate_burst: 10, read_per_s: 30 }
sim_bounds: { max_supply_drift_per_day: 0.03, max_npc_share_drop_per_day: 0.05 }  # configctl simulate fails beyond these

# rules.yaml  (also served to the client via /config/public)
version: 1
max_build_slope_deg: 8.0
```

Where a formula above names a plain variable that is not in the table
(`plot_value_per_m2`, `kind_mult`, `share`, `hour_profile`,
`weather_factor`, `radius`, `value`, `expected_rate`, `market_rent`,
`asked_rent`), the caller binds it, as the formula's documented context.
T04 documents each formula's variable set in code. T03 must only use the
variables listed for each key.

## Additions (after the cross-task review; binding)

**This contract is the complete key list.** T04 types exactly these keys,
with `deny_unknown_fields`. T03 must not add keys beyond them; anything
missing goes in a contract change request. Additional keys:

```yaml
# businesses.yaml — per category, in addition to the keys above:
#   omt: ["cafe|*", "shop|coffee"]   # OpenMapTiles poi class|subclass patterns: a verbatim copy of web/js/city/poi-categories.js
#   osm: { amenity: [cafe], shop: [coffee] }   # the raw OSM tags that Planetiler's OpenMapTiles profile maps into those classes (for T05)
#   weather_mult: { rain: 1.25, hot: 1.3 }      # optional
share_of_coicop: { cafe: { "11": 0.20 }, restaurant: { "11": 0.45 }, bar: { "11": 0.15, "02": 0.3 }, hotel: { "11": 0.20 }, groceries: { "01": 0.9 }, … }

# housing.yaml
unit_area_m2: 60.0
rental_band: 0.5                 # unit rent within ±50% of the computed unit rent
max_failed_rent_days: 3

# economy.yaml
auction: { min_increment_ratio: 0.01, min_increment_coins: 1.0, fire_sale_days: 90 }

# bond.yaml
nudge_radius_m: 5000.0
choice_radius_m: 2000.0
visit_radius_m: 1500.0           # routine place search radius
max_hobbies: 3
budget: { default_share_of_wage: 0.15, max_share_of_wage: 0.5 }   # × hourly wage × 8

# features.yaml
auth: { magic_links_per_hour: 3, token_minutes: 15 }
featured_city: { name: Budapest, country: HU, lon: 19.04, lat: 47.50 }   # GET /geo fallback; optional, this is the default

# routine.yaml
holidays: { HU: ["01-01", "03-15", "05-01", "08-20", "10-23", "11-01", "12-25", "12-26"], default: ["01-01", "12-25"] }  # fixed dates only in v1

# names.yaml — words also contain category words:
#   words.<locale>.category: { cafe: Café, … }   (all 13 categories)
```

- **Office workplaces:** `office` is a valid workplace kind (domain.md).
  `Bundle::validate` must accept it.
- **Hazards:** a radius of 0 (e.g. drought) means "no building damage".
  The code skips the formula.

### Admin additions (T25)

```yaml
# features.yaml
flags: { …, admin_test_hazards: false }
# bond.yaml
system_messages: [maintenance_soon, maintenance_done, welcome_event, server_restart, economy_update]
```

Admin users are **not** config. They come from the secret `ADMIN_USERS`
(argon2id hashes), because the bundle is published to NATS and partly
served publicly.

## Process settings (environment)

Not part of the bundle; read once at start.

| Variable | Service | Meaning |
|---|---|---|
| `JWT_SECRET` | api, rt | HS256 secret. The shipped dev value is refused unless `TERRA_DEV=1` |
| `TERRA_DEV` | api, rt | `1` allows the dev `JWT_SECRET`. Never set outside a laptop |
| `COOKIE_DOMAIN` | api | `Domain` of the session cookie, for example `.terrastead.world`, so sign-in carries to `business.terrastead.world`. Unset locally |
| `BUSINESS_URL` | api | Where the business portal lives, served as `business_url` in `GET /config/public`. Default `/business/` |
| `SMTP_HOST`, `SMTP_PORT` | api | Mail relay |
| `SMTP_TLS` | api | `off` (Mailpit), `starttls` (port 587, any other value) or `tls` (implicit TLS, port 465) |
| `SMTP_USERNAME`, `SMTP_PASSWORD` | api | Turn on SMTP authentication when the username is set |
| `API_TRUSTED_PROXIES`, `RT_TRUSTED_PROXIES` | api, rt | Peers whose `X-Forwarded-For` / `X-Real-IP` is believed (`terra_core::net`) |
