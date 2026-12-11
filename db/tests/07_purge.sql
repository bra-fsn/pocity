-- Rolled back by make test-db-sql.
-- Retention: 48h idempotency, 7d notifications, 35d business hours,
-- 14d city hours except 00:00 UTC.

do $t$
declare
  acct uuid := '00000000-0000-7000-8000-000000000070';
  biz uuid := '00000000-0000-7000-8000-000000000071';
  kept_idem uuid := '00000000-0000-7000-8000-000000000072';
  old_idem uuid := '00000000-0000-7000-8000-000000000073';
  kept_note uuid := '00000000-0000-7000-8000-000000000074';
  old_note uuid := '00000000-0000-7000-8000-000000000075';
  as_of timestamptz := timestamptz '2026-06-15 12:00:00+00';
begin
  insert into game.accounts (account_id, email, display_name)
  values (acct, 'purge@example.com', 'Purge');

  insert into game.idempotency (key, account_id, endpoint, status, response, created_at)
  values
    (kept_idem, acct, '/api/me', 200, '{}', as_of - interval '1 hour'),
    (old_idem, acct, '/api/me', 200, '{}', as_of - interval '49 hours');

  insert into game.notifications (id, account_id, kind, payload, created_at)
  values
    (kept_note, acct, 'hello', '{}', as_of - interval '1 day'),
    (old_note, acct, 'hello', '{}', as_of - interval '8 days');

  insert into game.businesses (
    business_id, plot_id, owner, city_id, category, name_parts
  ) values (
    biz, 'w9002', acct, 37244, 'cafe', '{"adj":"sunny","noun":"bear"}'
  );

  insert into game.business_hourly (business_id, hour, customers, revenue, costs)
  values
    (biz, as_of - interval '1 day', 3, 100, 40),
    (biz, as_of - interval '36 days', 3, 100, 40);

  insert into game.city_hourly (city_id, hour, metrics)
  values
    (37244, as_of - interval '1 day', '{"members":0}'),
    (37244, timestamptz '2026-05-01 00:00:00+00', '{"members":0}'),
    (37244, timestamptz '2026-05-01 01:00:00+00', '{"members":0}');

  perform game.purge_old(as_of);

  if exists (select 1 from game.idempotency where key = old_idem) then
    raise exception 'purge: old idempotency row kept';
  end if;
  if not exists (select 1 from game.idempotency where key = kept_idem) then
    raise exception 'purge: fresh idempotency row deleted';
  end if;
  if exists (select 1 from game.notifications where id = old_note) then
    raise exception 'purge: old notification kept';
  end if;
  if not exists (select 1 from game.notifications where id = kept_note) then
    raise exception 'purge: fresh notification deleted';
  end if;
  if exists (
    select 1 from game.business_hourly
    where business_id = biz and hour = as_of - interval '36 days'
  ) then
    raise exception 'purge: old business hour kept';
  end if;
  if not exists (
    select 1 from game.business_hourly
    where business_id = biz and hour = as_of - interval '1 day'
  ) then
    raise exception 'purge: fresh business hour deleted';
  end if;
  if exists (
    select 1 from game.city_hourly
    where city_id = 37244 and hour = timestamptz '2026-05-01 01:00:00+00'
  ) then
    raise exception 'purge: old non-midnight city hour kept';
  end if;
  if not exists (
    select 1 from game.city_hourly
    where city_id = 37244 and hour = timestamptz '2026-05-01 00:00:00+00'
  ) then
    raise exception 'purge: midnight city sample deleted';
  end if;
  if not exists (
    select 1 from game.city_hourly
    where city_id = 37244 and hour = as_of - interval '1 day'
  ) then
    raise exception 'purge: fresh city hour deleted';
  end if;
end
$t$;
