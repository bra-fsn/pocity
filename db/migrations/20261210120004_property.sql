-- Owned plots. NPC plots have no row here.

create table game.holdings (
  plot_id text primary key,
  owner uuid references game.accounts (account_id),
  status text not null,
  city_id bigint not null,
  geom_frozen public.geometry(MultiPolygon, 4326) not null,
  acquired_at timestamptz not null,
  acquired_price bigint not null,
  condition real not null default 1.0,
  damage real not null default 0.0,
  quality_level smallint not null default 0,
  floors_added smallint not null default 0,
  style jsonb not null default '{}',
  insured boolean not null default false,
  tax_arrears bigint not null default 0,
  arrears_since timestamptz,
  bankrupt_since timestamptz,
  fire_sale_price bigint,
  created_at timestamptz not null default now(),
  constraint holdings_status_chk check (status in ('owned', 'bankrupt', 'landmark')),
  constraint holdings_damage_chk check (damage >= 0::real and damage <= 1::real)
);

create index holdings_owner_idx on game.holdings (owner);
create index holdings_city_idx on game.holdings (city_id);
create index holdings_status_idx on game.holdings (status);
create index holdings_geom_gix on game.holdings using gist (geom_frozen);
