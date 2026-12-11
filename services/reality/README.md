# Reality service

Brings published economic statistics and public hazard feeds into the game.
The game never calls those sources itself. This service writes
`game.reality_snapshots` and `game.hazard_events`, publishes
`world.reality.updated` and `world.hazard.new`, and stores the raw download
under `terra-private/reality/raw/<source>/<UTC date>/`.

```bash
python -m reality economy --once
python -m reality hazards --once
python -m reality loop
```

`loop` is what the container runs. It polls hazards every 10 minutes and
builds economy snapshots once a day at 03:00 UTC. It also subscribes to
`admin.reality.refresh` and runs the economy fetch as soon as a message
arrives. `--once` does a single pass and exits non-zero if a snapshot fails
validation or a feed cannot be fetched.

`REALITY_COUNTRIES` (for example `HU,AT`) is an optional debug filter. Unset
or empty means every World Bank economy except regional aggregates.

## Economy snapshot

One row per country per version. A new version is inserted only when the
JSON changed. `effective_at` is the insert time (UTC). `sources` names the
series and year. `fallbacks` lists fields that were not observed for that
country.

Missing comparable figures (rates, PPP dollars, price-level ratios) use the
median of the country's World Bank region, then its income group, then the
world median. `ppp_factor` is a currency unit, so a borrowed median is stored
and listed in `fallbacks`, but it is not used to convert that country's local
wages. Those wages fall back to other countries' PPP wages instead.

| Field | Primary source | If it is missing |
|---|---|---|
| `ppp_factor` | World Bank `PA.NUS.PPP`, latest year between 0.000001 and 10,000,000. Smaller factors round to 0 at the stored precision (Venezuela's latest published factor is about 1e-11) | Region, then income, then world median. Not used to convert wages |
| `price_level_ratio` | World Bank `PA.NUS.PPPC.RF` when that series is still published. It is currently archived, so the same definition is used: `PA.NUS.PPP` / `PA.NUS.FCRF` for a shared year | Same median chain |
| `cpi_rate` | IMF WEO `PCPIPCH` for the current calendar year, when the bulk file can be downloaded. Otherwise World Bank `FP.CPI.TOTL.ZG` / 100 | Same median chain |
| `gdp_pc_ppp` | World Bank `NY.GDP.PCAP.PP.CD` | Same median chain |
| `consumption_pc_ppp_per_day` | World Bank `NE.CON.PRVT.PC.KD` (constant 2015 USD per head) times `PA.NUS.FCRF` / `PA.NUS.PPP` / 365, using a year when all three exist | `0.55 * gdp_pc_ppp / 365` |
| `policy_rate` | World Bank `FR.INR.LEND` / 100 minus 3 percentage points, when that result is between -5% and 100% | `data/policy_rates.csv` for that country, else the `DEFAULT` row (listed as a fallback) |
| `wage_growth_rate` | Year-over-year change of ILOSTAT mean monthly earnings | `cpi_rate + 0.01` |
| `wages_ppp_per_hour` | ILOSTAT mean hourly earnings by sex and occupation, total sex, ISCO-08 major groups 1–9, local currency / observed `ppp_factor`. ISCO-88 is used only when a country has no ISCO-08 rows | Missing majors: country mean (ISCO total, else the mean of the majors present) times `data/isco_ratios.csv`. No local series, or no observed PPP factor: regional, then income, then world median of PPP wages, else a GDP anchor (`0.5 * gdp_pc_ppp / 1800`) times the ratio table. Values are clamped to 1..500 |
| `min_wage_ppp_per_hour` | ILOSTAT statutory monthly minimum wage / observed `ppp_factor` / `(40 * 52 / 12)` | `0.45` times the median of the nine occupational wages |
| `coicop_shares` | Eurostat HBS `hbs_str_t211`, unit PM (per mille), latest year with all of CP01–CP12, EU-27 only. Greece is `EL` in Eurostat and `GR` here | `data/coicop_defaults.csv` by World Bank region, then income group, then `DEFAULT`. Shares are rescaled to sum to 1 |
| `hazard_rates` | `data/hazard_baseline.csv` | Country row, else region row, else `DEFAULT` |

World Bank calls are bulk: one `/v2/country` list, then
`/v2/country/all/indicator/<id>?format=json&per_page=20000` for
`PA.NUS.PPP`, `PA.NUS.PPPC.RF`, `FP.CPI.TOTL.ZG`, `NY.GDP.PCAP.PP.CD`,
`NE.CON.PRVT.PC.KD`, `FR.INR.LEND`, and `PA.NUS.FCRF`. The exchange-rate
series also converts consumption and, when `PA.NUS.PPPC.RF` is missing,
the price-level ratio.

ILOSTAT retired the ids named in the original task note
(`EAR_4HRL_SEX_OCU_CUR_NB_A`, `EAR_4MTH_SEX_ECO_CUR_NB_A`). The bulk API now
returns "deprecated or invalid dataset". The successors, which are the same
statistics, are:

- `EAR_EHRA_SEX_OCU_NB_A` — average hourly earnings by sex and occupation (local currency), including `OCU_ISCO08_1` … `OCU_ISCO08_9`
- `EAR_EMTA_SEX_NB_A` — average monthly earnings by sex (local currency), total sex, for the growth rate
- `EAR_INEE_NOC_NB_A` — monthly minimum wage (local currency)

`data/isco_ratios.csv` is a fixed occupational premium relative to the
country mean (the nine ratios average to 1). It is not an ILO extract.
`data/policy_rates.csv` is a hand-maintained central-bank proxy, used only
when the lending-rate series is missing or unusable. `data/coicop_defaults.csv`
is a coarse regional pattern for countries outside the EU HBS, in the same
12 COICOP divisions. `data/hazard_baseline.csv` is an order-of-magnitude
annual probability that a building is damaged, by country where listed and
by World Bank region otherwise. It is not a verbatim EM-DAT download (that
catalogue requires registration). The shape matches the examples in the
design notes: a few thousandths per building per year, higher on known
flood, quake, and cyclone coasts.

## Hazard events

`event_id` is `<source>:<id>`. Rows are upserted. `world.hazard.new` is
published only for an id that was not already in `game.hazard_events`.
The payload is `{event_id, kind, severity, bbox:[w,s,e,n], ts}`.

An event is kept when its footprint intersects the imported registry bbox,
or when `severity >= 0.6` (world-news), or when no bbox is available. The
bbox is `registry.import_meta` key `bbox` (`w,s,e,n`). If that table is not
there yet, `REGISTRY_BBOX` is the same four numbers. With neither set, the
service does not invent an extract and keeps every fetched event.

| Feed | What is kept | Severity | Footprint |
|---|---|---|---|
| USGS `significant_week.geojson` and `4.5_day.geojson` | `type=earthquake` and magnitude ≥ 5. The same USGS id is stored once | `clamp((M - 5) / 3, 0, 1)` | Point buffered by `HAZARD_RADIUS_EARTHQUAKE_KM` (default 60). A circle that crosses the antimeridian is a multipolygon, and its published bbox wraps (`west > east`) |
| GDACS event list (tropical cyclones, floods, volcanoes, droughts, wildfires). GDACS earthquakes are not ingested; USGS already covers them | Current events. Green 0.2, orange 0.6, red 1.0 | Alert level | Polygon from the event geometry link when it responds; otherwise the point buffered by kind: flood 15 km, fire 8 km, storm 40 km, volcano 20 km, drought 0 (a point) |
| NASA FIRMS VIIRS area CSV | Only when `FIRMS_MAP_KEY` is set. An empty key logs once and skips the feed | `clamp(FRP / 100, 0.2, 1)`, or 0.3 when FRP is absent | Fire radius, 8 km |

Geometry links that time out are abandoned after a few failures so one slow
GDACS polygon endpoint cannot stall the poll. The point buffer is used instead.

## Cadence, licence, attribution

| Source | Cadence | Licence and attribution |
|---|---|---|
| World Bank API | Daily, with the 03:00 UTC economy run. A few dozen bulk calls | [CC BY 4.0](https://www.worldbank.org/en/about/legal/terms-of-use-for-datasets). Attribute the World Bank |
| IMF World Economic Outlook bulk file | Same daily run, when `imf.org` serves the file | IMF copyright. Use is free with attribution to the IMF World Economic Outlook. A 403 falls back to World Bank CPI; the snapshot `sources` says which one was used |
| ILOSTAT bulk CSV | Same daily run | [ILOSTAT terms](https://ilostat.ilo.org/data/). Attribute the ILO |
| Eurostat `hbs_str_t211` | Same daily run | [Eurostat reuse policy](https://ec.europa.eu/eurostat/help/copyright-notice). Attribute Eurostat / the European Commission |
| USGS earthquake GeoJSON | Every 10 minutes | US Government work, public domain. Attribute the U.S. Geological Survey |
| GDACS event API | Every 10 minutes | GDACS (European Commission / UN). Attribute GDACS |
| NASA FIRMS | Every 10 minutes, only with a MAP key | NASA open data. Attribute NASA FIRMS (LANCE / EOSDIS) |
| Static CSV tables in `data/` | Shipped with the image; change by editing the files | See the notes above. Not a substitute for the licensed microdata |

## Configuration

From the environment (see the repo `.env.example`):

- `DATABASE_URL` — `terra_reality`
- `NATS_URL`
- `S3_ENDPOINT`, `S3_REGION`, `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY`, `S3_FORCE_PATH_STYLE`, `S3_BUCKET_PRIVATE`
- `REALITY_COUNTRIES` — optional ISO2 list
- `HAZARD_RADIUS_EARTHQUAKE_KM` — default 60
- `FIRMS_MAP_KEY` — empty skips FIRMS
- `REGISTRY_BBOX` — optional `w,s,e,n` used only when `registry.import_meta` has no `bbox`

Other hazard radii are the figures in `hazards.yaml` (`flood` 15, `fire` 8,
`storm` 40, `volcano` 20, `drought` 0). The reality container does not mount
the config bundle.

Logs are JSON lines on stdout. Tokens, the database URL, and `FIRMS_MAP_KEY`
are not logged.

## Tests

```bash
pytest
ruff check
```

Fixtures under `tests/fixtures/` are trimmed recorded responses. They cover
parsing, fallbacks, validation, unchanged versions, and hazard severity and
deduplication.
