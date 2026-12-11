-- Rolled back by make test-db-sql.
-- A repeated idempotency key returns the same tx and does not post again.
-- A null key posts a new tx every time.
-- A replay with a different kind raises idem_kind_mismatch.
-- post_tx_ex reports inserted / replayed.

do $t$
declare
  player text := 'player:00000000-0000-7000-8000-000000000003';
  idem uuid := '22222222-2222-7222-8222-222222222203';
  tx1 uuid;
  tx2 uuid;
  tx_null_a uuid;
  tx_null_b uuid;
  bal1 bigint;
  bal2 bigint;
  n int;
  ins boolean;
  idem_k uuid := '22222222-2222-7222-8222-222222222204';
  raised boolean := false;
begin
  tx1 := game.post_tx(
    'starter_grant',
    idem,
    null,
    null,
    null,
    '{}'::jsonb,
    array[player, 'system:mint'],
    array[400::bigint, -400::bigint]
  );
  select balance into bal1 from game.balances where account = player;

  tx2 := game.post_tx(
    'starter_grant',
    idem,
    null,
    null,
    null,
    '{}'::jsonb,
    array[player, 'system:mint'],
    array[9999::bigint, -9999::bigint]
  );
  select balance into bal2 from game.balances where account = player;

  if tx1 is distinct from tx2 then
    raise exception 'idempotency: ids % and %', tx1, tx2;
  end if;
  if bal1 <> 400 or bal2 <> 400 then
    raise exception 'idempotency: balances % %', bal1, bal2;
  end if;

  select count(*)::int into n from game.ledger_entries where tx_id = tx1;
  if n <> 2 then
    raise exception 'idempotency: entry count %', n;
  end if;

  tx_null_a := game.post_tx(
    'wage',
    null,
    null,
    null,
    null,
    '{}'::jsonb,
    array[player, 'system:mint'],
    array[10::bigint, -10::bigint]
  );
  tx_null_b := game.post_tx(
    'wage',
    null,
    null,
    null,
    null,
    '{}'::jsonb,
    array[player, 'system:mint'],
    array[10::bigint, -10::bigint]
  );
  if tx_null_a = tx_null_b then
    raise exception 'idempotency: null key collapsed two txs';
  end if;

  select balance into bal2 from game.balances where account = player;
  if bal2 <> 420 then
    raise exception 'idempotency: null-key balance %', bal2;
  end if;

  select e.inserted into ins from game.post_tx_ex(
    'wage', idem_k, null, null, null, '{}'::jsonb,
    array[player, 'system:mint'], array[5::bigint, -5::bigint]) as e;
  if ins is not true then
    raise exception 'idempotency: first post_tx_ex inserted=%', ins;
  end if;
  select e.inserted into ins from game.post_tx_ex(
    'wage', idem_k, null, null, null, '{}'::jsonb,
    array[player, 'system:mint'], array[5::bigint, -5::bigint]) as e;
  if ins is not false then
    raise exception 'idempotency: replay inserted=%', ins;
  end if;

  begin
    perform game.post_tx(
      'starter_grant', idem_k, null, null, null, '{}'::jsonb,
      array[player, 'system:mint'], array[5::bigint, -5::bigint]);
  exception when others then
    if sqlerrm = 'idem_kind_mismatch' then
      raised := true;
    else
      raise;
    end if;
  end;
  if not raised then
    raise exception 'idempotency: kind mismatch did not raise';
  end if;
end
$t$;
