-- Admin audit log and holdings.frozen. The admin_adjustment ledger kind is in
-- the ledger migration's kind check.
-- holdings.frozen is specified as a T02 column. It is not in the property
-- migration, so this file adds it if it is still missing.
-- terra_app may insert and select admin_audit, not update or delete.

alter table game.holdings
  add column if not exists frozen boolean not null default false;

comment on column game.holdings.frozen is
  'When true, API mutations and tick arrears, bankruptcy, auction, and hazard processing skip this plot.';

create table game.admin_audit (
  id uuid primary key,
  at timestamptz not null default now(),
  admin text not null,
  action text not null,
  target_kind text not null,
  target_id text not null,
  reason text not null,
  request jsonb not null,
  result jsonb not null,
  ip inet,
  created_at timestamptz not null default now()
);

comment on table game.admin_audit is
  'Append-only record of committed admin actions. Preview requests are rolled back and leave no row.';

create index admin_audit_at_idx on game.admin_audit (at desc);
create index admin_audit_admin_idx on game.admin_audit (admin, at desc);
create index admin_audit_action_idx on game.admin_audit (action, at desc);
create index admin_audit_target_idx on game.admin_audit (target_kind, target_id, at desc);

create unique index admin_audit_idem_uidx
  on game.admin_audit (admin, action, (request ->> 'idempotency_key'))
  where request ? 'idempotency_key';

create function game.admin_audit_append_only()
returns trigger
language plpgsql
as $function$
begin
  raise exception 'admin_audit is append-only' using errcode = '55000';
end;
$function$;

comment on function game.admin_audit_append_only() is
  'Rejects UPDATE and DELETE on game.admin_audit.';

create trigger admin_audit_append_only
  before update or delete on game.admin_audit
  for each row
  execute function game.admin_audit_append_only();

revoke all on function game.admin_audit_append_only() from public;

revoke update, delete on game.admin_audit from terra_app;
grant select, insert on game.admin_audit to terra_app;
grant select on game.admin_audit to terra_ro;
revoke insert, update, delete on game.admin_audit from terra_ro;
