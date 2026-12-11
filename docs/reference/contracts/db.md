# Contract: databases

One PostgreSQL 17 instance with PostGIS 3, database `terra`, and two
schemas:

- **`registry`**: the read-only world, imported from OSM by T05
  (osm2pgsql). The game reads it and never writes it.
- **`game`**: all game state, created by T02's migrations.

All other code accesses the database through `terra-db` (T10). The
Python services (T05, T07) write their own tables directly.

Roles, created by T01's init script:

| Role | Rights |
|---|---|
| `terra_migrate` | DDL |
| `terra_app` | DML on `game`, read on `registry` |
| `terra_registry` | DDL and DML on `registry` |
| `terra_reality` | Insert and update on `game.reality_snapshots` and `game.hazard_events` |

## Schema `registry` (owned by T05)

```sql
registry.cities (
  city_id      bigint primary key,        -- OSM relation id
  name         text not null,             -- local name
  names        jsonb not null default '{}',  -- {"en":"Budapest","de":"Budapest",...}
  admin_level  smallint not null,
  country      char(2) not null,
  tz           text not null,             -- IANA, e.g. Europe/Budapest
  population   integer,                   -- from OSM tag, may be null
  geom         geometry(MultiPolygon,4326) not null,
  center       geometry(Point,4326) not null
);  -- GIST(geom)

registry.buildings (
  plot_id      text primary key,          -- w123 / r456
  geom         geometry(MultiPolygon,4326) not null,
  centroid     geometry(Point,4326) not null,
  area_m2      real not null,             -- geodesic footprint area
  height_m     real,                      -- from height / building:levels*3.2
  levels       smallint,
  building_tag text,                      -- OSM building=*, e.g. apartments, house, yes
  kind         text not null,             -- PlotKind
  category     text,                      -- primary BusinessCategory, if any
  civic_kind   text,                      -- CivicKind, if any
  city_id      bigint,                    -- containing city (centroid)
  landuse      text,                      -- landuse class under the centroid
  address      text,                      -- "Street 12", may be null
  base_m       real,                      -- min ground elevation under the footprint (m)
  slope_deg    real,                      -- atan((max-min ground)/footprint diameter)
  buildable    boolean,                   -- slope_deg <= config rules.max_build_slope_deg (8) and not in water
  osm_version  integer not null
);  -- GIST(geom), GIST(centroid), BTREE(city_id)

registry.pois (
  poi_id       text primary key,
  plot_id      text,                      -- matched building, may be null
  geom         geometry(Point,4326) not null,
  name         text,
  names        jsonb not null default '{}',
  osm_key      text not null,             -- amenity / shop / tourism / leisure ...
  osm_value    text not null,             -- cafe / supermarket ...
  category     text,                      -- BusinessCategory, if a business
  civic_kind   text                       -- CivicKind, if civic
);  -- GIST(geom), BTREE(plot_id)

registry.import_meta (key text primary key, value text);  -- extract name, timestamp, counts
```

## Schema `game` (owned by T02)

The amount types: `bigint` holds centi-coins, and `real` or `double
precision` hold ratios. Every table has `created_at timestamptz not null
default now()` unless stated otherwise.

```sql
-- accounts & auth
game.accounts (
  account_id     uuid primary key,
  email          citext unique not null,
  display_name   text not null,              -- built from name-builder parts, see config names.yaml
  locale         text not null default 'en',
  status         text not null default 'active',   -- active | suspended
  session_ver    integer not null default 0,       -- JWT "ver"; bumped on logout
  onboarded      boolean not null default false,
  last_seen_at   timestamptz,
  fresh_start_at timestamptz                 -- last fresh start (cooldown)
);
game.login_tokens (
  token_hash  bytea primary key,             -- sha256 of the emailed token
  account_id  uuid,                          -- null until first login creates the account
  email       citext not null,
  expires_at  timestamptz not null,
  used_at     timestamptz
);
game.idempotency (
  key         uuid primary key,
  account_id  uuid not null,
  endpoint    text not null,
  status      smallint not null,
  response    jsonb not null
);  -- rows older than 48h deleted by the tick housekeeping

-- avatar
game.avatars (
  account_id        uuid primary key references game.accounts,
  city_id           bigint not null,          -- current city
  lon               double precision not null,
  lat               double precision not null,
  home_plot_id      text,                     -- null when homeless
  housing           text not null,            -- Housing
  profession        text not null,
  seniority         text not null default 'junior',
  hours_worked      integer not null default 0,
  training          jsonb,                    -- {"profession":"nurse","school_poi":"w1","until":"...","fee_paid":true}
  workplace_poi_id  text,                     -- NPC workplace (registry.pois)
  workplace_business_id uuid,                 -- or a player business
  wage_override     bigint,                   -- per hour, when employed by a player
  needs             jsonb not null,           -- {"food":80,"rest":80,"fun":80}
  traits            jsonb not null default '{}',
  hobbies           text[] not null default '{}',
  daily_budget      bigint not null,          -- cap on discretionary spending per local day
  travel            jsonb,                    -- {"from":[lon,lat],"to":[lon,lat],"to_city":123,"mode":"train","depart":"...","arrive":"..."}
  activity          jsonb not null default '{}'  -- current routine step: {"kind":"work","place_id":"n1","lon":19.05,"lat":47.5,"until":"..."}
);

-- ledger
game.ledger_tx (
  tx_id      uuid primary key,
  kind       text not null,                 -- LedgerKind
  idem_key   uuid unique,                   -- client intent or deterministic tick key
  tick_hour  timestamptz,
  city_id    bigint,
  plot_id    text,
  meta       jsonb not null default '{}'
);
game.ledger_entries (
  tx_id    uuid not null references game.ledger_tx,
  line     integer not null,
  account  text not null,                   -- LedgerAccount text form
  amount   bigint not null,                 -- + credit, - debit; sum per tx = 0
  primary key (tx_id, line)
);  -- BTREE(account, tx_id)
game.balances (
  account    text primary key,
  balance    bigint not null default 0,
  updated_at timestamptz not null default now()
);
-- A deferred constraint trigger, or the posting function below, rejects any tx whose entries do not sum to 0.
-- Function game.post_tx(kind, idem_key, tick_hour, city_id, plot_id, meta, accounts text[], amounts bigint[])
--   → tx_id. It inserts the tx and its entries, updates balances in the same transaction, and
--   raises 'insufficient_funds' if a player:/escrow: balance would go below 0.
--   It is idempotent on idem_key: on a repeat it returns the existing tx_id, and raises
--   'idem_kind_mismatch' when the stored kind differs from the requested one.
--   game.post_tx_ex(...) is the implementation: it returns (tx_id, inserted), so callers can
--   tell a replay (no coins counted) from a new post.
--   system:mint and system:burn keep NO balances row (locking them would serialise every writer);
--   their totals are ledger_entries lines. game.coin_supply() = sum of all non-system balances.

-- property
game.holdings (
  plot_id         text primary key,          -- registry.buildings.plot_id
  owner           uuid,                      -- null for landmark
  status          text not null,             -- owned | bankrupt | landmark
  city_id         bigint not null,
  geom_frozen     geometry(MultiPolygon,4326) not null,  -- copied from registry at acquisition
  acquired_at     timestamptz not null,
  acquired_price  bigint not null,
  condition       real not null default 1.0,
  damage          real not null default 0.0, -- 0..1 from hazards
  quality_level   smallint not null default 0,
  floors_added    smallint not null default 0,
  style           jsonb not null default '{}',  -- palette/style preset ids (no free values)
  insured         boolean not null default false,
  tax_arrears     bigint not null default 0,
  arrears_since   timestamptz,
  bankrupt_since  timestamptz,
  fire_sale_price bigint
);  -- BTREE(owner), BTREE(city_id), BTREE(status)

game.market_listings (               -- player-to-player sale offers
  plot_id    text primary key references game.holdings,
  seller     uuid not null,
  ask_price  bigint not null
);

game.auctions (
  auction_id  uuid primary key,
  plot_id     text not null,
  city_id     bigint not null,
  kind        text not null,                -- AuctionKind
  min_bid     bigint not null,
  starts_at   timestamptz not null,
  ends_at     timestamptz not null,
  status      text not null default 'open',
  winner      uuid,
  winning_bid bigint
);  -- partial unique index: one open auction per plot
game.bids (
  auction_id uuid not null references game.auctions,
  bidder     uuid not null,
  amount     bigint not null,               -- escrowed via ledger kind bid_escrow
  placed_at  timestamptz not null default now(),
  primary key (auction_id, bidder)
);

game.rentals (
  rental_id     uuid primary key,
  plot_id       text not null,
  city_id       bigint not null,
  landlord      uuid,                       -- null = NPC landlord
  tenant        uuid,                       -- null = vacant, or NPC tenant when tenant_npc
  tenant_npc    boolean not null default false,
  rent_per_day  bigint not null,
  area_m2       real not null,
  status        text not null,              -- RentalStatus
  started_at    timestamptz,
  ended_at      timestamptz
);  -- BTREE(city_id,status), BTREE(tenant); NPC listings are created on demand when a player rents an NPC vacancy

game.businesses (
  business_id   uuid primary key,
  plot_id       text not null,
  owner         uuid not null,
  city_id       bigint not null,
  category      text not null,              -- BusinessCategory
  name_parts    jsonb not null,             -- name-builder part ids, e.g. {"adj":"sunny","noun":"bear"}
  price_level   text not null default 'standard',
  hours         text not null default 'day',
  staff         smallint not null default 1,
  quality       real not null default 0.5,
  status        text not null default 'open',
  origin_poi_id text,                       -- the real POI taken over, if any
  opened_at     timestamptz not null default now()
);  -- BTREE(city_id, category)
game.business_hourly (
  business_id uuid not null,
  hour        timestamptz not null,
  customers   integer not null,
  revenue     bigint not null,
  costs       bigint not null,
  primary key (business_id, hour)
);  -- kept 35 days

-- bank
game.mortgages (
  mortgage_id uuid primary key,
  account_id  uuid not null,
  plot_id     text not null,
  principal   bigint not null,
  balance     bigint not null,
  apr         double precision not null,
  payment_per_day bigint not null,
  status      text not null default 'active',  -- active | repaid | defaulted
  missed_days smallint not null default 0
);
game.deposits (
  account_id uuid primary key,
  amount     bigint not null default 0,      -- mirrors ledger account; kept for interest calc
  apr        double precision not null
);

-- cities
game.city_state (
  city_id            bigint primary key,
  members            integer not null default 0,
  property_tax_rate  double precision not null,  -- yearly fraction of value
  sales_tax_rate     double precision not null,
  zoning             jsonb not null default '{}', -- {"<landuse or district>":[allowed categories]}
  inactivity_n       smallint not null,
  npc_council        boolean not null default true,
  budget             jsonb not null default '{}', -- {"parks":0.3,"roads":0.4,"buses":0.3}
  price_index        double precision not null default 1.0,  -- reality-driven, compounding per tick
  wage_index         double precision not null default 1.0,
  vacancy_rate       double precision not null default 0.05,
  updated_at         timestamptz not null default now()
);
game.city_hourly (
  city_id bigint not null,
  hour    timestamptz not null,
  metrics jsonb not null,                    -- see events.md "city metrics"
  primary key (city_id, hour)
);

-- bond
game.place_familiarity (
  account_id uuid not null, place_id text not null,  -- poi_id or business_id
  visits integer not null default 0, level smallint not null default 0,
  last_visit timestamptz,
  primary key (account_id, place_id)
);
game.stamps (
  account_id uuid not null, city_id bigint not null, stamp text not null,  -- category / civic kind / 'park' / 'viewpoint'
  at timestamptz not null default now(),
  primary key (account_id, city_id, stamp)
);
game.friendships (
  a uuid not null, b uuid not null,          -- a < b
  meets integer not null default 0, level smallint not null default 0, last_meet timestamptz,
  primary key (a, b)
);
game.diary_facts (
  account_id uuid not null, day date not null, seq smallint not null,
  fact jsonb not null,                       -- {"k":"visit","place":"n1","cat":"cafe","weather":"rain","mood":"happy"}
  primary key (account_id, day, seq)
);
game.daily_choices (
  account_id uuid not null, day date not null, slot text not null,  -- DailySlot
  options jsonb not null,                    -- [{"id":"n1","kind":"place","cat":"cafe"}, ...]
  chosen text,
  primary key (account_id, day, slot)
);
game.notifications (
  id uuid primary key, account_id uuid not null,
  kind text not null, payload jsonb not null, read_at timestamptz
);  -- BTREE(account_id, created_at); deleted after 7 days

-- civic
game.council_members (city_id bigint, account_id uuid, since timestamptz not null, missed_votes smallint not null default 0, primary key (city_id, account_id));
game.proposals (
  proposal_id uuid primary key, city_id bigint not null, proposer uuid not null,
  lever text not null, value jsonb not null, status text not null default 'open', -- open | passed | rejected
  opens_at timestamptz not null, closes_at timestamptz not null
);
game.votes (proposal_id uuid, account_id uuid, yes boolean not null, primary key (proposal_id, account_id));
game.elections (
  election_id uuid primary key, city_id bigint not null, phase text not null,
  notice_at timestamptz not null, candidacy_at timestamptz not null, voting_at timestamptz not null, closes_at timestamptz not null
);
game.candidates (election_id uuid, account_id uuid, primary key (election_id, account_id));
game.ballots (election_id uuid, voter uuid, candidate uuid not null, primary key (election_id, voter));

-- reality (written by T07)
game.reality_snapshots (
  country     char(2) not null,
  version     integer not null,
  effective_at timestamptz not null,
  data        jsonb not null,                -- see config.md "reality snapshot"
  primary key (country, version)
);
game.hazard_events (
  event_id    text primary key,
  kind        text not null,                 -- HazardKind
  severity    real not null,                 -- 0..1 normalised
  geom        geometry(Geometry,4326) not null,  -- footprint (polygon) or point+radius buffered
  starts_at   timestamptz not null,
  source      jsonb not null,                -- raw summary + link
  processed_at timestamptz                   -- set by the tick when damage is applied
);

-- ops
game.tick_runs (
  city_id bigint not null, hour timestamptz not null,
  started_at timestamptz not null, finished_at timestamptz, status text not null, -- running | done | failed
  error text, primary key (city_id, hour)
);
game.active_cities (city_id bigint primary key, since timestamptz not null default now());
-- a city is "active" while it has ≥ 1 member or ≥ 1 avatar present; maintained by the API and tick
```

Indexes not listed above are up to T02, guided by the access patterns
in [api.md](api.md) and the tick stages.

## Additions (after the cross-task review; binding)

```sql
-- rentals: per-unit + failure counter
alter: game.rentals add column unit_no smallint not null default 1,
                     add column failed_days smallint not null default 0;
       unique (plot_id, unit_no) where status <> 'ended'

-- avatars: daily counters (reset when spent_day <> local date)
alter: game.avatars add column spent_day date,
                    add column spent_today bigint not null default 0,
                    add column nudges_today smallint not null default 0;

-- businesses: hint throttle
alter: game.businesses add column last_hint_day date;

-- city_state: budget effects are separate from the council's budget split
alter: game.city_state add column budget_effects jsonb not null default '{}';
```

T02 writes these directly into the original `create table` statements;
they are shown here as alterations only for readability.

- **`city_state` rows are created on demand**, from config defaults
  (`economy.default_taxes`, `civic.levers.*.default`,
  `housing.vacancy.base_rate`), by `terra-db::cities::ensure_state` the
  first time a city is touched. The T02 seed rows are only examples.
- **Lever precedence:** `game.city_state` is the source of truth. The
  `config_city` KV overlay is a read cache, so the API needs no database
  round-trip.
- **New role `terra_ro`:** select on `game` and `registry`. Used by
  Grafana. Created by T01's init; T02 grants it.
- **`terra_reality`** also gets select on `game.reality_snapshots`,
  `game.hazard_events` and `registry.import_meta`.
- **`registry.import_meta`** holds, among others, the keys `bbox`
  (`"w,s,e,n"`), `extract`, `built_at` and `osm_timestamp`. T05 writes
  them.

### Admin additions (T25)

- `game.holdings.frozen boolean not null default false` (T02).
- `game.admin_audit` (`id uuid pk, at timestamptz, admin text, action
  text, target_kind text, target_id text, reason text, request jsonb,
  result jsonb, ip inet`), created by **T25's own migration**. The role
  `terra_app` gets insert and select only.
