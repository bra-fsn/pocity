# Recreate the scratch test database

The DB integration tests (`#[ignore]`d, so `cargo test` stays offline) need a
database with the migrations applied and the small registry fixture loaded.
They run against the scratch database `terra_test`, never `terra`.

Prerequisites: `.env` exists (superuser and role passwords), the compose
Postgres is up on `127.0.0.1:5432` (`make up`), the `terrastead-migrate:latest`
image is built, and `psql` is on the host.

1. Recreate the database. The script drops `terra_test`, creates it with the
   roles, extensions and default privileges (mirroring
   `deploy/local/postgres/init/01-roles.sh`), applies `db/migrations/` with
   the migrate image and loads `db/tests/fixtures/registry_min.sql`:

   ```bash
   db/tests/fixtures/recreate_test_db.sh
   ```

2. Point the tests at it, for example:

   ```bash
   DATABASE_URL="postgres://terra_app:$TERRA_APP_PASSWORD@127.0.0.1:5432/terra_test" \
     cargo test -p terra-db -- --ignored
   ```

`make test-db` runs the ignored tests against the main `terra` database
instead. Schema and migration rules are in [db/README.md](../../db/README.md).
