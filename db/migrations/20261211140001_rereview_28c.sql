-- Re-review 28c: three small schema changes.
--
-- 1. `travel` and `training` use SQL NULL for "none". A jsonb `'null'` made the
--    tick's compare-and-set miss every never-travelled avatar. Normalise what
--    exists and forbid it from now on.
-- 2. `tick_runs.run_token` identifies the worker that owns a running hour; the
--    heartbeat and the `done` mark are conditioned on it, so a run that was
--    taken over can no longer commit.
-- 3. `idempotency.attempt` identifies the request attempt that owns a pending
--    claim; `finish` and `abandon` are conditioned on it.

update game.avatars set travel = null where travel = 'null'::jsonb;
update game.avatars set training = null where training = 'null'::jsonb;

alter table game.avatars
  add constraint avatars_travel_not_json_null check (travel is null or travel <> 'null'::jsonb),
  add constraint avatars_training_not_json_null check (training is null or training <> 'null'::jsonb);

alter table game.tick_runs add column run_token uuid;
comment on column game.tick_runs.run_token is
  'Set by claim_run; heartbeat and mark_done require it, so a taken-over run cannot commit.';

alter table game.idempotency add column attempt uuid;
comment on column game.idempotency.attempt is
  'The attempt that owns a pending claim; finish and abandon require it.';

-- 4. The api locks a balance row before it reads other tables that a post to it
--    would change (releasing escrow while a bid is placed). `terra_app` has no
--    UPDATE on `game.balances`, so the lock goes through a definer function,
--    in the account order `post_tx` uses.
create function game.lock_balances(p_accounts text[])
returns void
language sql
security definer
set search_path = pg_catalog, pg_temp
as $function$
  select 1 from game.balances where account = any(p_accounts) order by account for update;
$function$;

revoke all on function game.lock_balances(text[]) from public;
grant execute on function game.lock_balances(text[]) to terra_app;

comment on function game.lock_balances(text[]) is
  'Lock the balance rows of the accounts (account order, like post_tx) until the transaction ends. Missing rows are skipped.';
