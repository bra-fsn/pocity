-- Player-to-player listings, auctions, and rentals.

create table game.market_listings (
  plot_id text primary key references game.holdings (plot_id),
  seller uuid not null references game.accounts (account_id),
  ask_price bigint not null,
  created_at timestamptz not null default now()
);

create index market_listings_seller_idx on game.market_listings (seller);

create table game.auctions (
  auction_id uuid primary key,
  plot_id text not null,
  city_id bigint not null,
  kind text not null,
  min_bid bigint not null,
  starts_at timestamptz not null,
  ends_at timestamptz not null,
  status text not null default 'open',
  winner uuid references game.accounts (account_id),
  winning_bid bigint,
  created_at timestamptz not null default now(),
  constraint auctions_kind_chk check (kind in ('fire_sale', 'city_auction')),
  constraint auctions_status_chk check (status in ('open', 'settled', 'cancelled'))
);

-- One open auction per plot. Settled and cancelled rows stay as history.
create unique index auctions_open_plot_uidx
  on game.auctions (plot_id)
  where status = 'open';

create index auctions_status_ends_idx on game.auctions (status, ends_at);
create index auctions_city_idx on game.auctions (city_id);
create index auctions_winner_idx on game.auctions (winner);

create table game.bids (
  auction_id uuid not null references game.auctions (auction_id),
  bidder uuid not null references game.accounts (account_id),
  amount bigint not null,
  placed_at timestamptz not null default now(),
  created_at timestamptz not null default now(),
  primary key (auction_id, bidder)
);

create index bids_bidder_idx on game.bids (bidder);

create table game.rentals (
  rental_id uuid primary key,
  plot_id text not null,
  city_id bigint not null,
  landlord uuid references game.accounts (account_id),
  tenant uuid references game.accounts (account_id),
  tenant_npc boolean not null default false,
  rent_per_day bigint not null,
  area_m2 real not null,
  status text not null,
  started_at timestamptz,
  ended_at timestamptz,
  unit_no smallint not null default 1,
  failed_days smallint not null default 0,
  created_at timestamptz not null default now(),
  constraint rentals_status_chk check (status in ('listed', 'occupied', 'ended')),
  constraint rentals_unit_no_chk check (unit_no >= 1),
  constraint rentals_failed_days_chk check (failed_days >= 0)
);

comment on column game.rentals.unit_no is
  'Flat unit within the building, from 1 up to the building unit count.';

comment on column game.rentals.area_m2 is
  'Area of this unit.';

comment on column game.rentals.failed_days is
  'Consecutive days rent collection failed.';

-- One live unit per (plot, unit_no). Ended rows stay so the unit can be listed again.
create unique index rentals_active_unit_uidx
  on game.rentals (plot_id, unit_no)
  where status <> 'ended';

create index rentals_city_status_idx on game.rentals (city_id, status);
create index rentals_tenant_idx on game.rentals (tenant);
create index rentals_landlord_idx on game.rentals (landlord);
create index rentals_plot_idx on game.rentals (plot_id);
