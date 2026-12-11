-- Avatar state. One row per account.
-- activity JSON uses place_id (a poi id or business id).

create table game.avatars (
  account_id uuid primary key references game.accounts (account_id),
  city_id bigint not null,
  lon double precision not null,
  lat double precision not null,
  home_plot_id text,
  housing text not null,
  profession text not null,
  seniority text not null default 'junior',
  hours_worked integer not null default 0,
  training jsonb,
  workplace_poi_id text,
  workplace_business_id uuid,
  wage_override bigint,
  needs jsonb not null,
  traits jsonb not null default '{}',
  hobbies text[] not null default '{}',
  daily_budget bigint not null,
  travel jsonb,
  activity jsonb not null default '{}',
  spent_day date,
  spent_today bigint not null default 0,
  nudges_today smallint not null default 0,
  created_at timestamptz not null default now(),
  constraint avatars_housing_chk check (housing in ('homeless', 'renter', 'owner')),
  constraint avatars_seniority_chk check (seniority in ('junior', 'regular', 'senior')),
  constraint avatars_hobbies_chk check (
    hobbies <@ array[
      'sport', 'reading', 'cinema', 'music', 'food',
      'nature', 'shopping', 'nightlife', 'culture'
    ]::text[]
  )
);

comment on column game.avatars.activity is
  'Current routine step. Example: {"kind":"work","place_id":"n1","lon":19.05,"lat":47.5,"until":"..."}';

comment on column game.avatars.spent_day is
  'Local date that spent_today and nudges_today apply to.';

create index avatars_city_idx on game.avatars (city_id);
create index avatars_home_plot_idx on game.avatars (home_plot_id);
create index avatars_workplace_business_idx on game.avatars (workplace_business_id);
