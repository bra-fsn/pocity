-- Privileges for the roles created by cluster init.
-- terra_migrate owns the game objects. Ledger writes go through post_tx.

do $roles$
begin
  if not exists (select 1 from pg_roles where rolname = 'terra_app') then
    raise exception 'missing role terra_app';
  end if;
  if not exists (select 1 from pg_roles where rolname = 'terra_ro') then
    raise exception 'missing role terra_ro';
  end if;
  if not exists (select 1 from pg_roles where rolname = 'terra_reality') then
    raise exception 'missing role terra_reality';
  end if;
  if not exists (select 1 from pg_roles where rolname = 'terra_registry') then
    raise exception 'missing role terra_registry';
  end if;
  if not exists (select 1 from pg_roles where rolname = 'terra_migrate') then
    raise exception 'missing role terra_migrate';
  end if;
end
$roles$;

-- Security definer post_tx runs as the owner, so the owner must be able to
-- write the ledger tables. Reassign if a superuser applied the migrations.
do $own$
declare
  rel record;
  fn record;
begin
  for rel in
    select c.relname
    from pg_class as c
    join pg_namespace as n on n.oid = c.relnamespace
    where n.nspname = 'game'
      and c.relkind in ('r', 'p')
      and pg_get_userbyid(c.relowner) <> 'terra_migrate'
  loop
    execute format('alter table game.%I owner to terra_migrate', rel.relname);
  end loop;

  for fn in
    select p.proname, pg_get_function_identity_arguments(p.oid) as args
    from pg_proc as p
    join pg_namespace as n on n.oid = p.pronamespace
    where n.nspname = 'game'
      and pg_get_userbyid(p.proowner) <> 'terra_migrate'
  loop
    execute format(
      'alter function game.%I(%s) owner to terra_migrate',
      fn.proname,
      fn.args
    );
  end loop;
end
$own$;

grant usage on schema game to terra_app, terra_ro, terra_reality;

grant select, insert, update, delete on all tables in schema game to terra_app;

revoke insert, update, delete on
  game.ledger_tx,
  game.ledger_entries,
  game.balances
from terra_app;

grant select on all tables in schema game to terra_ro;

grant select, insert, update on
  game.reality_snapshots,
  game.hazard_events
to terra_reality;

revoke all on function game.uuid_v7() from public;
revoke all on function game.post_tx(
  text, uuid, timestamptz, bigint, text, jsonb, text[], bigint[]
) from public;
revoke all on function game.post_tx_ex(
  text, uuid, timestamptz, bigint, text, jsonb, text[], bigint[]
) from public;
revoke all on function game.coin_supply() from public;
revoke all on function game.purge_old(timestamptz) from public;

grant execute on function game.uuid_v7() to terra_app;
grant execute on function game.post_tx(
  text, uuid, timestamptz, bigint, text, jsonb, text[], bigint[]
) to terra_app;
grant execute on function game.post_tx_ex(
  text, uuid, timestamptz, bigint, text, jsonb, text[], bigint[]
) to terra_app;
grant execute on function game.coin_supply() to terra_app, terra_ro;
grant execute on function game.purge_old(timestamptz) to terra_app;

alter default privileges for role terra_migrate in schema game
  grant select, insert, update, delete on tables to terra_app;

alter default privileges for role terra_migrate in schema game
  grant select on tables to terra_ro;

alter default privileges for role terra_migrate in schema game
  revoke execute on functions from public;

alter default privileges for role terra_migrate in schema game
  grant execute on functions to terra_app;

alter default privileges for role terra_migrate in schema game
  grant usage, select on sequences to terra_app;

-- registry is owned by terra_registry. Membership (or superuser) is required
-- to grant on it. If cluster init already granted usage, keep going.
do $registry$
declare
  sess text := session_user;
  can_grant boolean;
begin
  if to_regnamespace('registry') is null then
    raise exception 'schema registry is missing';
  end if;

  select pg_has_role(sess, 'terra_registry', 'member')
      or coalesce((select rolsuper from pg_roles where rolname = sess), false)
    into can_grant;

  if can_grant then
    perform set_config('role', 'terra_registry', true);
    grant usage on schema registry to terra_app, terra_ro, terra_reality;
    grant select on all tables in schema registry to terra_app, terra_ro;
    if to_regclass('registry.import_meta') is not null then
      grant select on registry.import_meta to terra_reality;
    else
      raise notice 'registry.import_meta does not exist yet; grant terra_reality select after the registry import';
    end if;
    alter default privileges in schema registry
      grant select on tables to terra_app, terra_ro;
    perform set_config('role', 'none', true);
  elsif has_schema_privilege('terra_app', 'registry', 'usage')
        and has_schema_privilege('terra_ro', 'registry', 'usage')
        and has_schema_privilege('terra_reality', 'registry', 'usage')
  then
    raise notice 'registry usage is already granted; terra_migrate cannot refresh default privileges';
  else
    raise exception 'cannot grant on schema registry. As a superuser run: GRANT terra_registry TO terra_migrate';
  end if;
end
$registry$;
