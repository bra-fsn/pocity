# 03 — Config bundle (rules as data)

**Wave:** 1.
**Depends on:** nothing. It runs in parallel with T04: T04 writes the
validator and loader, you write the data.
**Owns:** `config/**`.

## Goal

Write every config file listed in
[contracts/config.md](../../../reference/contracts/config.md), with complete, sensible and
documented values, plus a JSON Schema for each. These numbers define the
first playable economy, so think about balance, not just syntax.

## Spec

1. **One YAML file per key** in the config.md table: `economy`,
   `professions`, `needs`, `businesses`, `housing`, `bank`, `hazards`,
   `travel`, `bond`, `civic`, `routine`, `names`, `features`, `rules`.
   - Each starts with `version: 1`.
   - Comment every non-obvious number with its unit and reasoning.
2. **Use the keys in config.md exactly.** Formulas (`*_expr`) may only
   use the documented variables and custom functions.
3. **`professions.yaml`:** all 30 professions from
   [contracts/domain.md](../../../reference/contracts/domain.md), each with:
   - the correct ISCO-08 unit-group code and major group;
   - an education tier;
   - `workplaces`: business categories or civic kinds (e.g. a teacher
     works at `school`, `university` or `college`; a cook at
     `restaurant` or `hotel`; a programmer at `office`).
   - **Note on `office`:** for professions that work in offices
     (programmer, designer, accountant, lawyer, clerk), use the
     workplace `office`. It means any `commercial`/`mixed` plot without a
     business, chosen deterministically. Document this in the file.
   - `training_days`: 2–21, rising with the education tier.
4. **`businesses.yaml`:** all 13 categories.
   - The `osm` tag lists must be **the same mapping** as
     `web/js/city/poi-categories.js`. Read that file and port it
     faithfully. List anything you moved or added.
   - `coicop`: the COICOP division that the demand share comes from.
   - `need`: which needs a visit restores, and by how much.
   - `base_ticket`: a typical PPP-dollar spend per customer. Sanity
     ranges:

     | Category | Coins |
     |---|---|
     | café | 5–8 |
     | restaurant | 15–30 |
     | groceries | 20–40 |
     | clothing | 40–80 |
     | electronics | 100–300 |
     | hotel | 80–150 per night |

   - `stock_ratio`, from real industry cost-of-goods shares. Sanity
     ranges:

     | Category | Share |
     |---|---|
     | groceries | 0.70–0.80 |
     | café | 0.25–0.35 |
     | restaurant | 0.30–0.35 |
     | clothing | 0.45–0.55 |

   - `capacity_per_m2_per_hour`;
   - a 24-entry `hour_profile`;
   - `weather_mult`.
   - The demand-share mapping (category → share of COICOP divisions) is
     a table `share_of_coicop` in the same file. COICOP 11 is split
     between café, restaurant, bar and hotel, for example.
5. **`names.yaml`:** for `en` and `hu`, **at least 80 adjectives and 80
   nouns** each, family-friendly, keyed by stable ASCII IDs (the same IDs
   across locales, translated values).
   - Also give per-category business words, e.g. `cafe: {en: Café, hu:
     Kávézó}`.
   - Exclude anything that could combine into something offensive.
     Avoid body parts, insults, violence and politics.
6. **`civic.yaml`:** the election calendar for at least `HU`, `DE`, `AT`,
   `SK`, `RO`, `GB`, `US` and `FR`, spread across the year, plus a
   default.
7. **`routine.yaml`:** a weekday and weekend schedule, the hobby → place
   mapping, and the indoor rule.
8. **JSON Schemas** in `config/schema/*.schema.json` (draft 2020-12):
   - `additionalProperties: false` everywhere;
   - ranges on every number;
   - `pattern` for expressions (`.+`).
9. **`config/README.md`:**
   - how the bundle is assembled;
   - the coin scale;
   - where each number came from;
   - how to change a rule safely: edit, run `configctl validate`, then
     `configctl simulate` (T04), then publish.
10. **A balance sanity sheet** `config/BALANCE.md` with worked examples
    for a Budapest junior barista, using the HU snapshot values in
    config.md:
    - hourly wage;
    - daily food spend;
    - a month of rent for a 40 m² flat;
    - the starter grant in days of living;
    - the value of a 1,000 m² commercial building;
    - the daily profit of a 120 m² café at standard settings.

    The numbers must land in a plausible range. Adjust the formulas'
    coefficients until they do, and show the arithmetic.

## Acceptance

- All files parse as YAML, and validate against their schemas with any
  standard validator (e.g. `check-jsonschema`). Document the command in
  the README.
- `configctl validate config/` passes once T04 lands. If T04 isn't merged
  yet, list in your report any expression that uses a function not in
  config.md.
- `BALANCE.md` shows, for a junior barista in Budapest:
  - net daily income above daily living costs (food plus rent) by
    20–60%;
  - a starter grant covering 3–5 weeks of rent and food;
  - a 120 m² café profitable at standard settings when the owner
    staffs it sensibly, but losing money when understaffed or overpriced.

## Out of scope

Code. You only write data, schemas and docs.

## Review amendments (binding; they override anything above)

- **Use only the keys in contracts/config.md,** including its
  "Additions" section. That list is complete and T04 types it strictly.
  If you need a new key, write a contract change request instead of
  adding it.
- **POI mapping:** `web/js/city/poi-categories.js` maps **OpenMapTiles
  `class|subclass`** patterns, not OSM tags. For each category, write:
  - `omt:` a **verbatim** copy of those patterns;
  - `osm:` the raw OSM tags that Planetiler's OpenMapTiles profile turns
    into those classes. Look them up in Planetiler's openmaptiles poi
    mapping (`Poi`/`PoiClass` source), and cite the version in a comment.

  T05 reads `osm`, and the client keeps `omt`, so both agree.
- Add the `grumpy` mood rule, which is already in config.md.
- `holidays` contains fixed dates only; movable holidays are a later
  improvement.
