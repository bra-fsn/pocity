-- Reality snapshots and hazard footprints. Written by the reality service.

create table game.reality_snapshots (
  country char(2) not null,
  version integer not null,
  effective_at timestamptz not null,
  data jsonb not null,
  created_at timestamptz not null default now(),
  primary key (country, version),
  constraint reality_snapshots_country_chk check (country ~ '^[A-Z]{2}$')
);

create index reality_snapshots_country_effective_idx
  on game.reality_snapshots (country, effective_at desc);

create table game.hazard_events (
  event_id text primary key,
  kind text not null,
  severity real not null,
  geom public.geometry(Geometry, 4326) not null,
  starts_at timestamptz not null,
  source jsonb not null,
  processed_at timestamptz,
  created_at timestamptz not null default now(),
  constraint hazard_events_kind_chk check (kind in (
    'earthquake', 'flood', 'fire', 'storm', 'volcano', 'drought'
  )),
  constraint hazard_events_severity_chk check (severity >= 0::real and severity <= 1::real)
);

create index hazard_events_geom_gix on game.hazard_events using gist (geom);
create index hazard_events_unprocessed_idx
  on game.hazard_events (starts_at)
  where processed_at is null;
