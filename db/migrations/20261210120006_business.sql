-- Player businesses and their hourly books.

create table game.businesses (
  business_id uuid primary key,
  plot_id text not null,
  owner uuid not null references game.accounts (account_id),
  city_id bigint not null,
  category text not null,
  name_parts jsonb not null,
  price_level text not null default 'standard',
  hours text not null default 'day',
  staff smallint not null default 1,
  quality real not null default 0.5,
  status text not null default 'open',
  origin_poi_id text,
  opened_at timestamptz not null default now(),
  last_hint_day date,
  created_at timestamptz not null default now(),
  constraint businesses_category_chk check (category in (
    'groceries', 'cafe', 'restaurant', 'bar', 'clothing', 'home',
    'pharmacy', 'vehicles', 'electronics', 'leisure', 'hobby',
    'personal_care', 'hotel'
  )),
  constraint businesses_price_level_chk check (price_level in ('budget', 'standard', 'premium')),
  constraint businesses_hours_chk check (hours in ('day', 'evening', 'late')),
  constraint businesses_status_chk check (status in ('open', 'closed'))
);

create index businesses_city_category_idx on game.businesses (city_id, category);
create index businesses_owner_idx on game.businesses (owner);
create index businesses_plot_idx on game.businesses (plot_id);

create table game.business_hourly (
  business_id uuid not null references game.businesses (business_id),
  hour timestamptz not null,
  customers integer not null,
  revenue bigint not null,
  costs bigint not null,
  created_at timestamptz not null default now(),
  primary key (business_id, hour)
);

create index business_hourly_hour_idx on game.business_hourly (hour);
