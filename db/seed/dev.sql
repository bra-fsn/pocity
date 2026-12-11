-- Dev seed. Run as terra_app after migrations:
--   make psql < db/seed/dev.sql
-- Safe to run again: existing rows are left as they are.
-- No accounts. Accounts are created only through the API.

-- Placeholder city ids until registry.cities is imported (T05).
-- Confirm with:
--   select city_id, name, admin_level, tz
--   from registry.cities
--   where name in ('Budapest', 'Pilisvörösvár');
-- Budapest is OSM relation 37244, admin_level 6 (the capital, not a district).
-- Pilisvörösvár is OSM relation 215943, admin_level 8.
-- Time zone Europe/Budapest lives on registry.cities, which T05 fills.
-- Other cities are created on demand from config defaults.

insert into game.city_state (
  city_id,
  members,
  property_tax_rate,
  sales_tax_rate,
  zoning,
  inactivity_n,
  npc_council,
  budget,
  price_index,
  wage_index,
  vacancy_rate,
  budget_effects
) values
  (
    37244,
    0,
    0.006,
    0.08,
    '{}',
    5,
    true,
    '{"parks":0.3,"roads":0.4,"buses":0.3}',
    1.0,
    1.0,
    0.05,
    '{}'
  ),
  (
    215943,
    0,
    0.006,
    0.08,
    '{}',
    5,
    true,
    '{"parks":0.3,"roads":0.4,"buses":0.3}',
    1.0,
    1.0,
    0.05,
    '{}'
  )
on conflict (city_id) do nothing;

-- Illustrative HU figures in the reality-snapshot shape. T07 replaces this
-- with a sourced snapshot when the numbers change.
insert into game.reality_snapshots (country, version, effective_at, data)
values (
  'HU',
  1,
  timestamptz '2026-01-01 00:00:00+00',
  $json$
  {
    "data_year": 2025,
    "ppp_factor": 197.3,
    "price_level_ratio": 0.53,
    "cpi_rate": 0.042,
    "wage_growth_rate": 0.061,
    "gdp_pc_ppp": 45200.0,
    "consumption_pc_ppp_per_day": 61.0,
    "policy_rate": 0.065,
    "min_wage_ppp_per_hour": 7.1,
    "wages_ppp_per_hour": {
      "1": 38.0,
      "2": 31.0,
      "3": 22.0,
      "4": 16.0,
      "5": 12.0,
      "6": 10.0,
      "7": 14.0,
      "8": 13.0,
      "9": 9.0
    },
    "coicop_shares": {
      "01": 0.17,
      "02": 0.05,
      "03": 0.04,
      "04": 0.22,
      "05": 0.05,
      "06": 0.04,
      "07": 0.13,
      "08": 0.03,
      "09": 0.08,
      "10": 0.01,
      "11": 0.08,
      "12": 0.10
    },
    "hazard_rates": {
      "flood": 0.004,
      "earthquake": 0.001,
      "fire": 0.002,
      "storm": 0.003
    },
    "sources": {
      "ppp_factor": "worldbank:PA.NUS.PPP:2025",
      "cpi_rate": "illustrative",
      "policy_rate": "illustrative"
    },
    "fallbacks": ["wages_ppp_per_hour"]
  }
  $json$::jsonb
)
on conflict (country, version) do nothing;
