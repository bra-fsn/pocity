# 07 — Reality service: economic data and hazard feeds

**Wave:** 1.
**Depends on:** T01 (Postgres role `terra_reality`, NATS, S3).
**Owns:** `services/reality/**`.

The tables come from T02. Code against the contract; your
integration test needs T02 merged.

## Goal

Bring the real world into the game:
- per-country **reality snapshots** (price levels, growth rates, wages by
  occupation, consumption, interest rates), from bulk open datasets;
- **hazard events** (earthquakes, floods, fires, storms), from public
  feeds.

Both are written to the database, announced on NATS, and archived raw to
S3. Nothing in the game ever calls these sources directly.

## Read first

- [contracts/config.md](../../../reference/contracts/config.md): the reality snapshot JSON,
  which is exact;
- [contracts/db.md](../../../reference/contracts/db.md): `reality_snapshots` and
  `hazard_events`;
- [contracts/events.md](../../../reference/contracts/events.md): `world.reality.updated`
  and `world.hazard.new`;
- [contracts/storage.md](../../../reference/contracts/storage.md): `terra-private/reality/raw/…`;
- the "Real weather" and "Events" sections of
  [docs/explanation/game-design.md](../../../explanation/game-design.md).

## Spec

Python 3.12, with `httpx`, `psycopg[binary]`, `nats-py`, `boto3`,
`pandas` and `shapely`. The entrypoint is `python -m reality`, with
subcommands `economy`, `hazards` and `loop`. `loop` runs hazards every 10
minutes and economy daily at 03:00 UTC.

### Economy (`reality/economy/`)

- **Countries: all of them, always.** Every country in the World Bank
  country list (about 217 economies, excluding regional aggregates)
  gets a snapshot.
  - **Request cost is the same as for one country:** World Bank
    indicators are fetched as `/country/all/indicator/<id>?format=json&per_page=20000`,
    one call per indicator, and the ILOSTAT and Eurostat files are
    whole-world bulk downloads anyway.
  - **Storage is trivial:** about 217 rows of a few KB per version.
  - **Every place on the map needs prices before any player arrives:**
    spectators browse quotes and rents anywhere, and NPC cities run on
    them.
  - **Missing data** falls back to the region's median, then the income
    group's median (both from the World Bank country metadata), with
    the gaps listed in `fallbacks`.
  - `REALITY_COUNTRIES` is an **optional debug filter** only; unset
    means all.
- **Sources:** bulk downloads, not per-request APIs. The World Bank API
  is acceptable because it is a bulk, keyless JSON endpoint called a few
  dozen times a day; cache everything to S3 raw.

| Field | Source |
|---|---|
| `ppp_factor` | World Bank `PA.NUS.PPP` (latest non-null) |
| `price_level_ratio` | `PA.NUS.PPPC.RF` |
| `cpi_rate` | `FP.CPI.TOTL.ZG`/100. If an IMF WEO current-year forecast is available in the bulk WEO CSV, use that instead, and record it in `sources` |
| `gdp_pc_ppp` | `NY.GDP.PCAP.PP.CD` |
| `consumption_pc_ppp_per_day` | `NE.CON.PRVT.PC.KD` converted to PPP with the PPP factor and exchange rate, ÷ 365. If missing, use `0.55 × gdp_pc_ppp / 365`, and list it in `fallbacks` |
| `policy_rate` | `FR.INR.LEND` minus 3pp as a proxy, or a static table `reality/data/policy_rates.csv` that you maintain. Record which one in `sources` |
| `wage_growth_rate` | ILOSTAT bulk CSV (`EAR_4MTH_SEX_ECO_CUR_NB_A` or the closest mean-earnings series), from the year-over-year change of the nominal mean wage. Fallback: `cpi_rate + 0.01` |
| `wages_ppp_per_hour` by ISCO major group 1–9 | ILOSTAT bulk "mean hourly earnings by occupation" (`EAR_4HRL_SEX_OCU_CUR_NB_A`), in local currency ÷ `ppp_factor`. Missing majors are filled from the country's mean × a fixed occupational ratio table (`reality/data/isco_ratios.csv`), and listed in `fallbacks` |
| `min_wage_ppp_per_hour` | ILOSTAT statutory minimum wage series ÷ PPP ÷ hours (40×52/12). Fallback: `0.45 ×` the median wage |
| `coicop_shares` | Eurostat HBS (`hbs_str_t211`) for EU countries. Otherwise a regional default table, `reality/data/coicop_defaults.csv`. Normalise so the shares sum to 1 |
| `hazard_rates` | A static table `reality/data/hazard_baseline.csv` per country, with a documented source (e.g. EM-DAT frequency). Keep it simple |

- **Write:** insert a new `game.reality_snapshots` row, at `version` =
  max + 1, **only if `data` changed**. Set `effective_at = now()`. Then
  publish `world.reality.updated {country, version}`.
- **Validation:**
  - every number is finite and within sane bounds (e.g. 0 <
    `ppp_factor` < 100000, and `wages_ppp_per_hour` values between 1
    and 500);
  - the snapshot has all the fields;
  - on failure: log, write nothing, and exit non-zero for `--once`.

### Hazards (`reality/hazards/`)

**Sources**, all public feeds polled by this one service:
- **USGS:** the GeoJSON feed `significant_week`, plus `4.5_day`. Only
  magnitude ≥ 5.0. `severity = clamp((M - 5) / 3, 0, 1)`. The footprint
  is the point buffered by `config hazards.radius_km.earthquake` (read
  from env `HAZARD_RADIUS_EARTHQUAKE_KM`, default 60).
- **GDACS:** the RSS/GeoJSON event list (floods, tropical cyclones,
  volcanoes, droughts, wildfires).
  - `severity` from the alert level: green 0.2, orange 0.6, red 1.0.
  - Fetch the event geometry if the feed provides a polygon link;
    otherwise buffer the point by kind.
- **NASA FIRMS** (optional, needs a free MAP_KEY via env): skip if the
  key is unset, and log that once.

**Write** `game.hazard_events` with `event_id = <source>:<id>`, as an
upsert. Publish `world.hazard.new {event_id, kind, severity, bbox}` only
for new IDs.

**Only keep events** whose footprint intersects a land area within the
imported registry bbox, **or** any event with severity ≥ 0.6 anywhere,
for world-news toasts. The bbox comes from `registry.import_meta` or env.

## Tests

`pytest` with recorded fixtures (saved responses under `tests/fixtures/`)
for:
- parsing each source;
- the fallbacks;
- snapshot validation;
- no new version when the data is unchanged;
- hazard severity mapping and deduplication.

## Acceptance

- `docker compose --profile data run --rm reality python -m reality economy --once`
  inserts snapshots for every country (at least 200), whose values match the shape in config.md,
  and prints the field sources.
- A second run inserts nothing (data unchanged).
- `... hazards --once` inserts recent significant earthquakes, and
  publishes on NATS. Check with `nats sub 'world.hazard.new'`.
- Raw downloads appear under `terra-private/reality/raw/`.
- `services/reality/README.md` documents each source, its licence and
  attribution, the update cadence, and the fallbacks.

## Review amendments (binding; they override anything above)

- **Database rights:** the role `terra_reality` can also select
  `reality_snapshots`, `hazard_events` and `registry.import_meta`.
  Read the bbox from the `import_meta` key `bbox`.
- `REALITY_COUNTRIES`, `HAZARD_RADIUS_EARTHQUAKE_KM` and `FIRMS_MAP_KEY`
  are already in `.env.example` (T01).

- Subscribe to the NATS subject `admin.reality.refresh`, and run the economy fetch immediately when it arrives (contracts/events.md, admin additions).
