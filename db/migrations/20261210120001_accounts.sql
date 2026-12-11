-- Accounts, login tokens, and request idempotency.

do $preflight$
begin
  if to_regtype('public.citext') is null then
    raise exception 'type citext is missing (extension citext, installed by cluster init)';
  end if;
  if to_regtype('public.geometry') is null then
    raise exception 'type geometry is missing (extension postgis, installed by cluster init)';
  end if;
  if to_regprocedure('pg_catalog.gen_random_uuid()') is null then
    raise exception 'gen_random_uuid() is missing';
  end if;
  if to_regnamespace('game') is null then
    raise exception 'schema game is missing (created by cluster init, owned by terra_migrate)';
  end if;
end
$preflight$;

create table game.accounts (
  account_id uuid primary key,
  email public.citext not null unique,
  display_name text not null,
  locale text not null default 'en',
  status text not null default 'active',
  session_ver integer not null default 0,
  onboarded boolean not null default false,
  last_seen_at timestamptz,
  fresh_start_at timestamptz,
  created_at timestamptz not null default now(),
  constraint accounts_status_chk check (status in ('active', 'suspended'))
);

create table game.login_tokens (
  token_hash bytea primary key,
  account_id uuid references game.accounts (account_id),
  email public.citext not null,
  expires_at timestamptz not null,
  used_at timestamptz,
  created_at timestamptz not null default now()
);

create index login_tokens_email_idx on game.login_tokens (email);
create index login_tokens_account_idx on game.login_tokens (account_id);

create table game.idempotency (
  key uuid primary key,
  account_id uuid not null references game.accounts (account_id),
  endpoint text not null,
  status smallint not null,
  response jsonb not null,
  created_at timestamptz not null default now()
);

create index idempotency_account_idx on game.idempotency (account_id);
create index idempotency_created_at_idx on game.idempotency (created_at);
