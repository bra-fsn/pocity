-- Append-only ledger. terra_app writes it only through game.post_tx.

create table game.ledger_tx (
  tx_id uuid primary key,
  kind text not null,
  idem_key uuid unique,
  tick_hour timestamptz,
  city_id bigint,
  plot_id text,
  meta jsonb not null default '{}',
  created_at timestamptz not null default now(),
  constraint ledger_tx_kind_chk check (kind in (
    'starter_grant',
    'wage',
    'npc_purchase',
    'purchase',
    'npc_sale_revenue',
    'plot_buy_npc',
    'plot_sell_npc',
    'plot_p2p',
    'transfer_tax',
    'rent',
    'property_tax',
    'sales_tax',
    'upkeep',
    'repair',
    'upgrade',
    'stock_cost',
    'staff_wage',
    'education_fee',
    'travel_fare',
    'insurance_premium',
    'insurance_payout',
    'deposit',
    'withdrawal',
    'deposit_interest',
    'mortgage_disbursement',
    'mortgage_payment',
    'bid_escrow',
    'bid_refund',
    'fire_sale',
    'escrow_release',
    'fresh_start_forfeit',
    'city_spend',
    'stamp_reward',
    'admin_adjustment'
  ))
);

create index ledger_tx_city_hour_idx on game.ledger_tx (city_id, tick_hour);
create index ledger_tx_tick_hour_idx on game.ledger_tx (tick_hour);

create table game.ledger_entries (
  tx_id uuid not null references game.ledger_tx (tx_id),
  line integer not null,
  account text not null,
  amount bigint not null,
  created_at timestamptz not null default now(),
  primary key (tx_id, line)
);

create index ledger_entries_account_tx_idx on game.ledger_entries (account, tx_id);

create table game.balances (
  account text primary key,
  balance bigint not null default 0,
  updated_at timestamptz not null default now(),
  created_at timestamptz not null default now()
);

-- UUIDv7: 48-bit unix millisecond timestamp, version nibble 7, RFC 4122 variant.
-- Postgres 17 has no built-in generator.
create function game.uuid_v7()
returns uuid
language plpgsql
volatile
set search_path = pg_catalog, pg_temp
as $function$
declare
  bytes bytea;
begin
  bytes := overlay(
    uuid_send(gen_random_uuid())
    placing substring(int8send((extract(epoch from clock_timestamp()) * 1000)::bigint) from 3)
    from 1 for 6
  );
  bytes := set_byte(bytes, 6, (get_byte(bytes, 6) & 15) | 112);
  bytes := set_byte(bytes, 8, (get_byte(bytes, 8) & 63) | 128);
  return encode(bytes, 'hex')::uuid;
end;
$function$;

comment on function game.uuid_v7() is
  'Time-ordered UUID version 7 (unix milliseconds plus random bits).';

-- post_tx_ex is the single implementation. It reports whether this call
-- inserted the transaction or found one with the same idempotency key.
-- A replay whose stored kind differs from p_kind raises idem_kind_mismatch:
-- the key was reused for something else.
--
-- Balance rows exist only for player:, escrow:, deposit: and treasury:
-- accounts. system:mint and system:burn have no balance row: every
-- transaction sums to zero, so locking them would serialise every writer
-- on one row. Their totals are in ledger_entries; game.coin_supply() is the
-- sum of the other balances.
create function game.post_tx_ex(
  p_kind text,
  p_idem uuid,
  p_tick_hour timestamptz,
  p_city bigint,
  p_plot text,
  p_meta jsonb,
  p_accounts text[],
  p_amounts bigint[]
)
returns table (tx_id uuid, inserted boolean)
language plpgsql
security definer
set search_path = pg_catalog, pg_temp
as $function$
declare
  v_tx uuid;
  v_existing uuid;
  v_existing_kind text;
  v_balance bigint;
  v_sum bigint;
  r record;
begin
  if p_idem is not null then
    select t.tx_id, t.kind
      into v_existing, v_existing_kind
    from game.ledger_tx as t
    where t.idem_key = p_idem;
    if v_existing is not null then
      if v_existing_kind is distinct from p_kind then
        raise exception 'idem_kind_mismatch' using errcode = 'P0001';
      end if;
      return query select v_existing, false;
      return;
    end if;
  end if;

  if p_accounts is null
     or p_amounts is null
     or coalesce(cardinality(p_accounts), 0) < 2
     or cardinality(p_accounts) is distinct from cardinality(p_amounts)
     or exists (
       select 1 from unnest(p_accounts) as account where account is null
     )
     or exists (
       select 1 from unnest(p_amounts) as amount where amount is null
     )
  then
    raise exception 'unbalanced_tx' using errcode = 'P0001';
  end if;

  select coalesce(sum(amount), 0)::bigint
    into v_sum
  from unnest(p_amounts) as amount;
  if v_sum <> 0 then
    raise exception 'unbalanced_tx' using errcode = 'P0001';
  end if;

  v_tx := game.uuid_v7();

  insert into game.ledger_tx (tx_id, kind, idem_key, tick_hour, city_id, plot_id, meta)
  values (
    v_tx,
    p_kind,
    p_idem,
    p_tick_hour,
    p_city,
    p_plot,
    coalesce(p_meta, '{}'::jsonb)
  )
  on conflict (idem_key) do nothing
  returning game.ledger_tx.tx_id into v_existing;

  if not found then
    -- Lost a race with a concurrent insert of the same key.
    select t.tx_id, t.kind
      into v_existing, v_existing_kind
    from game.ledger_tx as t
    where t.idem_key = p_idem;
    if v_existing_kind is distinct from p_kind then
      raise exception 'idem_kind_mismatch' using errcode = 'P0001';
    end if;
    return query select v_existing, false;
    return;
  end if;

  v_tx := v_existing;

  insert into game.ledger_entries (tx_id, line, account, amount)
  select v_tx, u.ord::integer, u.account, u.amount
  from unnest(p_accounts, p_amounts) with ordinality as u(account, amount, ord);

  -- Lock and update one account at a time, in sorted order, so two
  -- posters cannot deadlock. player:, escrow: and deposit: stay >= 0.
  -- system: accounts have no balance row (see above).
  for r in
    select u.account, sum(u.amount)::bigint as delta
    from unnest(p_accounts, p_amounts) as u(account, amount)
    where u.account not like 'system:%'
    group by u.account
    order by u.account collate "C"
  loop
    insert into game.balances (account)
    values (r.account)
    on conflict (account) do nothing;

    select b.balance
      into v_balance
    from game.balances as b
    where b.account = r.account
    for update;

    v_balance := v_balance + r.delta;

    if (r.account like 'player:%'
        or r.account like 'escrow:%'
        or r.account like 'deposit:%')
       and v_balance < 0
    then
      raise exception 'insufficient_funds' using errcode = 'P0001';
    end if;

    update game.balances
    set balance = v_balance,
        updated_at = now()
    where account = r.account;
  end loop;

  return query select v_tx, true;
end;
$function$;

comment on function game.post_tx_ex(
  text, uuid, timestamptz, bigint, text, jsonb, text[], bigint[]
) is
  'Post a balanced ledger transaction and report whether it was inserted (true) or replayed (false). A replay with a different kind raises idem_kind_mismatch. player:, escrow: and deposit: balances cannot go below 0. system: accounts keep no balance row.';

create function game.post_tx(
  p_kind text,
  p_idem uuid,
  p_tick_hour timestamptz,
  p_city bigint,
  p_plot text,
  p_meta jsonb,
  p_accounts text[],
  p_amounts bigint[]
)
returns uuid
language sql
security definer
set search_path = pg_catalog, pg_temp
as $function$
  select p.tx_id
  from game.post_tx_ex(
    p_kind, p_idem, p_tick_hour, p_city, p_plot, p_meta, p_accounts, p_amounts
  ) as p;
$function$;

comment on function game.post_tx(
  text, uuid, timestamptz, bigint, text, jsonb, text[], bigint[]
) is
  'Post a balanced ledger transaction. A non-null idempotency key returns the existing tx; a replay with a different kind raises idem_kind_mismatch. player:, escrow: and deposit: balances cannot go below 0.';

-- Every transaction sums to zero, so the balances of all non-system accounts
-- add up to what system:mint and system:burn have handed out, net.
create function game.coin_supply()
returns bigint
language sql
stable
set search_path = pg_catalog, pg_temp
as $function$
  select coalesce(sum(balance), 0)::bigint
  from game.balances
  where account not like 'system:%';
$function$;

comment on function game.coin_supply() is
  'Circulating centi-coins: the sum of all player:, escrow:, deposit: and treasury: balances, which equals -(minted) - (burned) because every transaction balances.';
