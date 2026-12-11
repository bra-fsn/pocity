-- Rolled back by make test-db-sql.
-- player:, escrow: and deposit: cannot go negative. system:mint has no balance row.

do $t$
declare
  player text := 'player:00000000-0000-7000-8000-000000000002';
  escrow text := 'escrow:00000000-0000-7000-8000-000000000002';
  deposit text := 'deposit:00000000-0000-7000-8000-000000000002';
  msg text;
  player_bal bigint;
  deposit_bal bigint;
  escrow_bal bigint;
  mint_bal bigint;
begin
  perform game.post_tx(
    'starter_grant',
    null,
    null,
    null,
    null,
    '{}'::jsonb,
    array[player, 'system:mint'],
    array[1000::bigint, -1000::bigint]
  );

  select balance into mint_bal from game.balances where account = 'system:mint';
  if found then
    raise exception 'overdraft: system:mint has a balance row %', mint_bal;
  end if;

  perform game.post_tx(
    'wage',
    null,
    null,
    null,
    null,
    '{}'::jsonb,
    array[player, 'system:mint'],
    array[500::bigint, -500::bigint]
  );

  perform game.post_tx(
    'deposit',
    null,
    null,
    null,
    null,
    '{}'::jsonb,
    array[player, deposit],
    array[-300::bigint, 300::bigint]
  );

  perform game.post_tx(
    'bid_escrow',
    null,
    null,
    null,
    null,
    '{}'::jsonb,
    array[player, escrow],
    array[-100::bigint, 100::bigint]
  );

  select balance into player_bal from game.balances where account = player;
  select balance into deposit_bal from game.balances where account = deposit;
  select balance into escrow_bal from game.balances where account = escrow;
  if player_bal <> 1100 or deposit_bal <> 300 or escrow_bal <> 100 then
    raise exception 'overdraft: setup balances % % %', player_bal, deposit_bal, escrow_bal;
  end if;

  begin
    perform game.post_tx(
      'npc_purchase',
      null,
      null,
      null,
      null,
      '{}'::jsonb,
      array[player, 'system:burn'],
      array[-5000::bigint, 5000::bigint]
    );
    raise exception 'overdraft_not_rejected';
  exception
    when raise_exception then
      get stacked diagnostics msg = message_text;
      if msg = 'overdraft_not_rejected' then
        raise exception 'overdraft: player debit was accepted';
      end if;
      if msg <> 'insufficient_funds' then
        raise exception 'overdraft: player got %', msg;
      end if;
  end;

  begin
    perform game.post_tx(
      'bid_refund',
      null,
      null,
      null,
      null,
      '{}'::jsonb,
      array[escrow, player],
      array[-500::bigint, 500::bigint]
    );
    raise exception 'overdraft_not_rejected';
  exception
    when raise_exception then
      get stacked diagnostics msg = message_text;
      if msg = 'overdraft_not_rejected' then
        raise exception 'overdraft: escrow debit was accepted';
      end if;
      if msg <> 'insufficient_funds' then
        raise exception 'overdraft: escrow got %', msg;
      end if;
  end;

  begin
    perform game.post_tx(
      'withdrawal',
      null,
      null,
      null,
      null,
      '{}'::jsonb,
      array[deposit, player],
      array[-500::bigint, 500::bigint]
    );
    raise exception 'overdraft_not_rejected';
  exception
    when raise_exception then
      get stacked diagnostics msg = message_text;
      if msg = 'overdraft_not_rejected' then
        raise exception 'overdraft: deposit debit was accepted';
      end if;
      if msg <> 'insufficient_funds' then
        raise exception 'overdraft: deposit got %', msg;
      end if;
  end;

  select balance into player_bal from game.balances where account = player;
  select balance into deposit_bal from game.balances where account = deposit;
  select balance into escrow_bal from game.balances where account = escrow;
  if player_bal <> 1100 or deposit_bal <> 300 or escrow_bal <> 100 then
    raise exception 'overdraft: balances changed % % %', player_bal, deposit_bal, escrow_bal;
  end if;
end
$t$;
