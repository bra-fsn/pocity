#!/bin/bash
# Drops and recreates the scratch database `terra_test` (never `terra`), applies
# the migrations with the terrastead-migrate image, and loads the registry
# fixture. Needs .env (superuser and role passwords) and the compose postgres
# on 127.0.0.1:5432. Mirrors deploy/local/postgres/init/01-roles.sh.
set -euo pipefail
cd "$(dirname "$0")/../../.."
set -a; . ./.env; set +a
export PGPASSWORD="$POSTGRES_PASSWORD"
DB=terra_test
HOST=${PGHOST:-127.0.0.1}
su() { psql -v ON_ERROR_STOP=1 -h "$HOST" -U "$POSTGRES_USER" "$@"; }

su -d postgres -c "drop database if exists $DB with (force)"
su -d postgres -c "create database $DB"
su -d "$DB" <<SQL
CREATE EXTENSION IF NOT EXISTS postgis;
CREATE EXTENSION IF NOT EXISTS citext;
CREATE EXTENSION IF NOT EXISTS pgcrypto;
CREATE SCHEMA IF NOT EXISTS game AUTHORIZATION terra_migrate;
CREATE SCHEMA IF NOT EXISTS registry AUTHORIZATION terra_registry;
REVOKE ALL ON SCHEMA game FROM PUBLIC;
REVOKE ALL ON SCHEMA registry FROM PUBLIC;
GRANT USAGE ON SCHEMA game TO terra_app, terra_ro, terra_reality;
GRANT USAGE, CREATE ON SCHEMA registry TO terra_registry;
GRANT USAGE ON SCHEMA registry TO terra_app, terra_ro, terra_reality;
GRANT CONNECT ON DATABASE $DB TO terra_migrate, terra_app, terra_registry, terra_reality, terra_ro;
GRANT CREATE ON SCHEMA public TO terra_migrate;
ALTER ROLE terra_migrate IN DATABASE $DB SET search_path TO game, public;
ALTER DEFAULT PRIVILEGES FOR ROLE terra_migrate IN SCHEMA game GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO terra_app;
ALTER DEFAULT PRIVILEGES FOR ROLE terra_migrate IN SCHEMA game GRANT USAGE, SELECT ON SEQUENCES TO terra_app;
ALTER DEFAULT PRIVILEGES FOR ROLE terra_migrate IN SCHEMA game GRANT SELECT ON TABLES TO terra_ro;
ALTER DEFAULT PRIVILEGES FOR ROLE terra_migrate IN SCHEMA game GRANT USAGE, SELECT ON SEQUENCES TO terra_ro;
ALTER DEFAULT PRIVILEGES FOR ROLE terra_registry IN SCHEMA registry GRANT SELECT ON TABLES TO terra_app, terra_ro, terra_reality;
ALTER DEFAULT PRIVILEGES FOR ROLE terra_registry IN SCHEMA registry GRANT USAGE, SELECT ON SEQUENCES TO terra_app, terra_ro, terra_reality;
SQL

docker run --rm --network host -v "$PWD/db:/db:ro" \
  -e DATABASE_URL="postgres://terra_migrate:${TERRA_MIGRATE_PASSWORD}@127.0.0.1:5432/$DB" \
  terrastead-migrate:latest

su -d "$DB" -f db/tests/fixtures/registry_min.sql
su -d "$DB" -f db/tests/fixtures/registry_api.sql
echo "terra_test ready"
