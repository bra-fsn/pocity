-- Familiarity, stamps, friendships, diary, daily choices, notifications.

create table game.place_familiarity (
  account_id uuid not null references game.accounts (account_id),
  place_id text not null,
  visits integer not null default 0,
  level smallint not null default 0,
  last_visit timestamptz,
  created_at timestamptz not null default now(),
  primary key (account_id, place_id)
);

create index place_familiarity_place_idx on game.place_familiarity (place_id);

create table game.stamps (
  account_id uuid not null references game.accounts (account_id),
  city_id bigint not null,
  stamp text not null,
  at timestamptz not null default now(),
  created_at timestamptz not null default now(),
  primary key (account_id, city_id, stamp)
);

create table game.friendships (
  a uuid not null references game.accounts (account_id),
  b uuid not null references game.accounts (account_id),
  meets integer not null default 0,
  level smallint not null default 0,
  last_meet timestamptz,
  created_at timestamptz not null default now(),
  primary key (a, b),
  constraint friendships_order_chk check (a < b)
);

create index friendships_b_idx on game.friendships (b);

create table game.diary_facts (
  account_id uuid not null references game.accounts (account_id),
  day date not null,
  seq smallint not null,
  fact jsonb not null,
  created_at timestamptz not null default now(),
  primary key (account_id, day, seq)
);

comment on column game.diary_facts.fact is
  'Example: {"k":"visit","place":"n1","cat":"cafe","weather":"rain","mood":"happy"}';

create table game.daily_choices (
  account_id uuid not null references game.accounts (account_id),
  day date not null,
  slot text not null,
  options jsonb not null,
  chosen text,
  created_at timestamptz not null default now(),
  primary key (account_id, day, slot),
  constraint daily_choices_slot_chk check (slot in ('morning', 'evening'))
);

create table game.notifications (
  id uuid primary key,
  account_id uuid not null references game.accounts (account_id),
  kind text not null,
  payload jsonb not null,
  read_at timestamptz,
  created_at timestamptz not null default now()
);

create index notifications_account_created_idx
  on game.notifications (account_id, created_at);

create index notifications_created_at_idx on game.notifications (created_at);
