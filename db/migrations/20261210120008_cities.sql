-- Per-city rules and hourly samples.
-- Rows are created on demand by the API. db/seed/dev.sql inserts two examples.

create table game.city_state (
  city_id bigint primary key,
  members integer not null default 0,
  property_tax_rate double precision not null,
  sales_tax_rate double precision not null,
  zoning jsonb not null default '{}',
  inactivity_n smallint not null,
  npc_council boolean not null default true,
  budget jsonb not null default '{}',
  price_index double precision not null default 1.0,
  wage_index double precision not null default 1.0,
  vacancy_rate double precision not null default 0.05,
  updated_at timestamptz not null default now(),
  budget_effects jsonb not null default '{}',
  created_at timestamptz not null default now()
);

comment on column game.city_state.budget_effects is
  'Effects of the current budget, stored apart from the council budget split.';

create table game.city_hourly (
  city_id bigint not null,
  hour timestamptz not null,
  metrics jsonb not null,
  created_at timestamptz not null default now(),
  primary key (city_id, hour)
);

create index city_hourly_hour_idx on game.city_hourly (hour);
