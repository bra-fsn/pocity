-- Rolled back by make test-db-sql. A balanced post updates supply and writes lines from 1.
-- system:mint keeps no balance row, so it is never locked or updated.

do $t$
declare
  player text := 'player:00000000-0000-7000-8000-000000000001';
  tx uuid;
  mint_rows int;
  burn_rows int;
  player_bal bigint;
  supply_before bigint;
  supply_after bigint;
  n int;
  lo integer;
  hi integer;
  total bigint;
begin
  supply_before := game.coin_supply();

  tx := game.post_tx(
    'starter_grant',
    '11111111-1111-7111-8111-111111111101',
    timestamptz '2026-01-01 00:00:00+00',
    37244,
    null,
    '{"source":"test"}'::jsonb,
    array[player, 'system:mint'],
    array[100000::bigint, -100000::bigint]
  );

  if tx is null then
    raise exception 'balanced: null tx id';
  end if;
  if substr(tx::text, 15, 1) <> '7' then
    raise exception 'balanced: version nibble %', substr(tx::text, 15, 1);
  end if;
  if substr(tx::text, 20, 1) not in ('8', '9', 'a', 'b') then
    raise exception 'balanced: variant nibble %', substr(tx::text, 20, 1);
  end if;

  select balance into player_bal from game.balances where account = player;
  select count(*)::int into mint_rows from game.balances where account = 'system:mint';
  select count(*)::int into burn_rows from game.balances where account = 'system:burn';
  supply_after := game.coin_supply();

  if player_bal <> 100000 then
    raise exception 'balanced: player balance %', player_bal;
  end if;
  if mint_rows <> 0 or burn_rows <> 0 then
    raise exception 'balanced: system account has a balance row (% %)', mint_rows, burn_rows;
  end if;
  if supply_after <> supply_before + 100000 then
    raise exception 'balanced: supply % -> %', supply_before, supply_after;
  end if;

  select count(*)::int, min(line), max(line), sum(amount)
    into n, lo, hi, total
  from game.ledger_entries
  where tx_id = tx;
  if n <> 2 or lo <> 1 or hi <> 2 or total <> 0 then
    raise exception 'balanced: entries count=% min=% max=% sum=%', n, lo, hi, total;
  end if;
end
$t$;
