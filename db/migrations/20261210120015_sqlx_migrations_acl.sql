-- sqlx stores _sqlx_migrations in the first schema on terra_migrate's
-- search_path, which is game. Default privileges would let terra_app rewrite
-- that history. Keep it readable and not writable.

do $do$
begin
  if to_regclass('game._sqlx_migrations') is not null then
    revoke insert, update, delete on game._sqlx_migrations from terra_app;
  end if;
end
$do$;
