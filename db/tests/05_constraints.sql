-- Rolled back by make test-db-sql.
-- Enum checks reject unknown values. Friendships require a < b.

do $t$
declare
  ok_id uuid := '00000000-0000-7000-8000-0000000000c1';
  bad_id uuid := '00000000-0000-7000-8000-0000000000c2';
  low_id uuid := '00000000-0000-7000-8000-0000000000c3';
  high_id uuid := '00000000-0000-7000-8000-0000000000c4';
begin
  insert into game.accounts (account_id, email, display_name, status)
  values
    (ok_id, 'enum-ok@example.com', 'Enum Ok', 'active'),
    (low_id, 'friend-low@example.com', 'Friend Low', 'suspended'),
    (high_id, 'friend-high@example.com', 'Friend High', 'active');

  begin
    insert into game.accounts (account_id, email, display_name, status)
    values (bad_id, 'enum-bad@example.com', 'Enum Bad', 'banned');
    raise exception 'enum: bad status was accepted';
  exception
    when check_violation then
      null;
  end;

  if exists (select 1 from game.accounts where account_id = bad_id) then
    raise exception 'enum: banned account was stored';
  end if;

  insert into game.friendships (a, b) values (low_id, high_id);

  begin
    insert into game.friendships (a, b) values (high_id, low_id);
    raise exception 'friendships: reversed pair was accepted';
  exception
    when check_violation then
      null;
  end;

  begin
    perform game.post_tx(
      'not_a_kind',
      null,
      null,
      null,
      null,
      '{}'::jsonb,
      array['system:mint', 'system:burn'],
      array[1::bigint, -1::bigint]
    );
    raise exception 'enum: bad ledger kind was accepted';
  exception
    when check_violation then
      null;
  end;
end
$t$;
