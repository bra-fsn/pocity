# Config bundle

Rules a designer may tune live here, not in code. `configctl` (T04) loads
every `config/*.yaml`, checks it against `config/schema/<file>.schema.json`,
compiles the CEL formulas, and publishes one bundle. The file name without
`.yaml` is the top-level key. Each file's `version` is informational. The
published bundle version is assigned at publish time.

`config/sim/` is the simulator scenario directory. T09 owns it. It is not
part of this bundle.

## Coin scale

1 coin is 1 PPP international dollar (World Bank, constant prices of the
reality snapshot's base year). Real wages and prices convert to coins with
no further factor. YAML amounts are coins, decimals allowed. The loader
stores centi-coins (×100). Formulas see coins.

## Files

| File | What it tunes |
|---|---|
| `economy.yaml` | Starter grant, plot value, rent yield, NPC market, taxes, upkeep, bankruptcy, auctions |
| `professions.yaml` | The 30 jobs: ISCO-08, education, workplaces, training |
| `needs.yaml` | Decay, sleep, productivity, mood (including grumpy) |
| `businesses.yaml` | The 13 categories, OpenMapTiles and OSM tag maps, demand |
| `housing.yaml` | Homeless penalty, unit size, rental band, vacancy |
| `bank.yaml` | Mortgage and deposit rates |
| `hazards.yaml` | Damage radius and size, insurance |
| `travel.yaml` | Speed-up and fares |
| `bond.yaml` | Familiarity, passport, friendships, daily budget |
| `civic.yaml` | Council size, election days, lever bounds |
| `routine.yaml` | Weekday and weekend schedule, hobbies, indoor rule, fixed holidays |
| `names.yaml` | Adjective, noun and category words for `en` and `hu` |
| `features.yaml` | Flags, rate limits, sim bounds, auth limits |
| `rules.yaml` | `max_build_slope_deg`, also served to the client |

## Where the numbers come from

- **Wages** are not in this bundle. The reality snapshot supplies PPP
  hourly wages by ISCO major group. Seniority multipliers are 0.8 / 1.0 /
  1.3, about the 25th, 50th and 75th percentile.
- **Plot value.** `plot_value_per_m2_expr` uses `gdp_pc_ppp` times 0.08
  times a mild city-size term. 0.08 is set so a Budapest flat, at the HU
  snapshot in `docs/reference/contracts/config.md`, rents near 22 coins per
  day for 40 m². The worked sum is in `BALANCE.md`. Rent is 5.5% of value
  per year, a mid-range European gross yield.
- **Tickets and stock ratios** are typical PPP spend per visit and
  cost-of-goods shares. Café, restaurant, groceries, clothing, electronics
  and hotel sit inside the ranges in the T03 task.
- **POI tags.** `omt` copies `web/js/city/poi-categories.js`. `osm` is the
  OpenStreetMap tags Planetiler OpenMapTiles **v3.16** turns into those
  classes. The citation is at the top of `businesses.yaml`.
- **Holidays** are fixed month-days only. Movable feasts are left out.
- **Elections** are one fixed day per country, spread across the year.

## Validate

Schemas are JSON Schema draft 2020-12. Unknown keys are rejected, numbers
have ranges, and every `*_expr` / `when_expr` must match `.+`.

Install [check-jsonschema](https://github.com/python-jsonschema/check-jsonschema)
(this bundle was checked with 0.40.0) and run, from the repo root:

```bash
for f in config/*.yaml; do
  base=$(basename "$f" .yaml)
  check-jsonschema --schemafile "config/schema/${base}.schema.json" "$f"
done
```

That loop does not look at `config/sim/`.

When T04 has landed, also run:

```bash
configctl validate config/
```

## Change a rule safely

1. Edit the YAML. Do not add keys: T04 rejects unknown fields. A missing
   key is a contract change, not a silent addition.
2. Run the `check-jsonschema` loop above.
3. Run `configctl validate config/` once T04 is available. It compiles
   every CEL formula and checks cross-references (workplaces, COICOP,
   name ids).
4. Run `configctl simulate config --city budapest --days 30` and read
   `BALANCE.md` against the new totals. `features.yaml` `sim_bounds` fails
   the simulate command if the coin supply or the NPC share moves too fast.
5. Publish with `configctl publish` when the bundle should go live.
   Services hot-swap. Do not publish an unvalidated file.

CEL formulas may use only the variables named for that key in
`docs/reference/contracts/config.md`, plus `min`, `max`, `clamp`, `exp`,
`ln`, `pow`, `sqrt`, `abs` and `floor`.
