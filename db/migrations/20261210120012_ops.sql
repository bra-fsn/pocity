-- Tick bookkeeping and retention.

create table game.tick_runs (
  city_id bigint not null,
  hour timestamptz not null,
  started_at timestamptz not null,
  finished_at timestamptz,
  status text not null,
  error text,
  created_at timestamptz not null default now(),
  primary key (city_id, hour),
  constraint tick_runs_status_chk check (status in ('running', 'done', 'failed'))
);

create index tick_runs_running_idx on game.tick_runs (city_id) where status = 'running';

create table game.active_cities (
  city_id bigint primary key,
  since timestamptz not null default now(),
  created_at timestamptz not null default now()
);

-- now is the caller's clock (the tick passes its game time).
create function game.purge_old(now timestamptz)
returns void
language plpgsql
set search_path = pg_catalog, pg_temp
as $function$
begin
  if $1 is null then
    raise exception 'purge_old requires a timestamp';
  end if;

  delete from game.idempotency
  where created_at < $1 - interval '48 hours';

  delete from game.notifications
  where created_at < $1 - interval '7 days';

  delete from game.business_hourly
  where hour < $1 - interval '35 days';

  delete from game.city_hourly
  where hour < $1 - interval '14 days'
    and extract(hour from hour at time zone 'UTC') <> 0;
end;
$function$;

comment on function game.purge_old(timestamptz) is
  'Delete expired idempotency, notification, business_hourly and city_hourly rows. City samples at 00:00 UTC are kept.';
