-- Rolled back by make test-db-sql.
-- terra_app reads the ledger and posts through post_tx.
-- When the session can become terra_app, the insert is attempted for real.

do $t$
declare
  post_sig regprocedure := 'game.post_tx(text,uuid,timestamptz,bigint,text,jsonb,text[],bigint[])'::regprocedure;
  registry_oid oid;
  import_meta oid;
  tx uuid;
begin
  if has_table_privilege('terra_app', 'game.ledger_entries', 'insert')
     or has_table_privilege('terra_app', 'game.ledger_entries', 'update')
     or has_table_privilege('terra_app', 'game.ledger_entries', 'delete')
     or has_table_privilege('terra_app', 'game.ledger_tx', 'insert')
     or has_table_privilege('terra_app', 'game.balances', 'update')
  then
    raise exception 'grants: terra_app can write the ledger';
  end if;

  if not has_table_privilege('terra_app', 'game.ledger_entries', 'select')
     or not has_table_privilege('terra_app', 'game.accounts', 'insert')
     or not has_table_privilege('terra_app', 'game.accounts', 'update')
     or not has_table_privilege('terra_app', 'game.accounts', 'delete')
     or not has_table_privilege('terra_app', 'game.reality_snapshots', 'insert')
  then
    raise exception 'grants: terra_app is missing ordinary dml';
  end if;

  if not has_function_privilege('terra_app', post_sig, 'execute')
     or not has_function_privilege('terra_app', 'game.coin_supply()'::regprocedure, 'execute')
     or not has_function_privilege('terra_app', 'game.purge_old(timestamptz)'::regprocedure, 'execute')
     or has_function_privilege('terra_ro', post_sig, 'execute')
     or not has_function_privilege('terra_app',
          'game.post_tx_ex(text, uuid, timestamptz, bigint, text, jsonb, text[], bigint[])'::regprocedure,
          'execute')
     or has_function_privilege('terra_ro',
          'game.post_tx_ex(text, uuid, timestamptz, bigint, text, jsonb, text[], bigint[])'::regprocedure,
          'execute')
  then
    raise exception 'grants: function privileges';
  end if;

  if not has_function_privilege('terra_ro', 'game.coin_supply()'::regprocedure, 'execute')
     or not has_table_privilege('terra_ro', 'game.accounts', 'select')
     or has_table_privilege('terra_ro', 'game.accounts', 'insert')
  then
    raise exception 'grants: terra_ro';
  end if;

  if not has_table_privilege('terra_reality', 'game.reality_snapshots', 'select')
     or not has_table_privilege('terra_reality', 'game.reality_snapshots', 'insert')
     or not has_table_privilege('terra_reality', 'game.reality_snapshots', 'update')
     or has_table_privilege('terra_reality', 'game.reality_snapshots', 'delete')
     or not has_table_privilege('terra_reality', 'game.hazard_events', 'insert')
     or has_table_privilege('terra_reality', 'game.accounts', 'insert')
  then
    raise exception 'grants: terra_reality';
  end if;

  select oid into registry_oid from pg_namespace where nspname = 'registry';
  if registry_oid is null
     or not has_schema_privilege('terra_app', registry_oid, 'usage')
     or not has_schema_privilege('terra_ro', registry_oid, 'usage')
     or not has_schema_privilege('terra_reality', registry_oid, 'usage')
  then
    raise exception 'grants: registry usage';
  end if;

  select c.oid into import_meta
  from pg_class as c
  where c.relnamespace = registry_oid
    and c.relname = 'import_meta';
  if import_meta is not null
     and not has_table_privilege('terra_reality', import_meta, 'select')
  then
    raise exception 'grants: terra_reality cannot read registry.import_meta';
  end if;

  if to_regclass('game._sqlx_migrations') is not null
     and (
       has_table_privilege('terra_app', 'game._sqlx_migrations', 'insert')
       or has_table_privilege('terra_app', 'game._sqlx_migrations', 'update')
       or has_table_privilege('terra_app', 'game._sqlx_migrations', 'delete')
     )
  then
    raise exception 'grants: terra_app can write _sqlx_migrations';
  end if;

  if pg_has_role(current_user, 'terra_app', 'member') then
    execute 'set local role terra_app';
    begin
      insert into game.ledger_entries (tx_id, line, account, amount)
      values ('00000000-0000-7000-8000-000000000099', 1, 'player:x', 1);
      raise exception 'grants: ledger insert was allowed';
    exception
      when insufficient_privilege then
        null;
    end;

    tx := game.post_tx(
      'starter_grant',
      null,
      null,
      null,
      null,
      '{}'::jsonb,
      array['player:00000000-0000-7000-8000-0000000000aa', 'system:mint'],
      array[100::bigint, -100::bigint]
    );
    if tx is null then
      raise exception 'grants: post_tx returned null';
    end if;

    insert into game.accounts (account_id, email, display_name)
    values ('00000000-0000-7000-8000-0000000000ab', 'grants-app@example.com', 'Grants');

    execute 'reset role';
  end if;
end
$t$;
