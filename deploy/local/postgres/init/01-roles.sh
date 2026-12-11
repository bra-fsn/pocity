#!/bin/bash
# Idempotent (re-run with `make db-roles`). Roles, extensions, and schemas. Table grants land with the
# migrations (T02) and the registry import (T05); default privileges below
# cover objects those roles create later.
set -euo pipefail

: "${POSTGRES_USER:?}"
: "${POSTGRES_DB:?}"
: "${TERRA_MIGRATE_PASSWORD:?}"
: "${TERRA_APP_PASSWORD:?}"
: "${TERRA_REGISTRY_PASSWORD:?}"
: "${TERRA_REALITY_PASSWORD:?}"
: "${TERRA_RO_PASSWORD:?}"

# Role passwords are applied with psql variables outside of dollar quotes.
# \gexec runs the generated CREATE/ALTER. A missing row runs nothing.
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" \
    -v migrate_password="$TERRA_MIGRATE_PASSWORD" \
    -v app_password="$TERRA_APP_PASSWORD" \
    -v registry_password="$TERRA_REGISTRY_PASSWORD" \
    -v reality_password="$TERRA_REALITY_PASSWORD" \
    -v ro_password="$TERRA_RO_PASSWORD" \
    -v dbname="$POSTGRES_DB" <<'SQL'
CREATE EXTENSION IF NOT EXISTS postgis;
CREATE EXTENSION IF NOT EXISTS citext;
CREATE EXTENSION IF NOT EXISTS pgcrypto;

SELECT format('CREATE ROLE terra_migrate LOGIN PASSWORD %L', :'migrate_password')
WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'terra_migrate')
\gexec
SELECT format('ALTER ROLE terra_migrate WITH LOGIN PASSWORD %L', :'migrate_password')
WHERE EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'terra_migrate')
\gexec

SELECT format('CREATE ROLE terra_app LOGIN PASSWORD %L', :'app_password')
WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'terra_app')
\gexec
SELECT format('ALTER ROLE terra_app WITH LOGIN PASSWORD %L', :'app_password')
WHERE EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'terra_app')
\gexec

SELECT format('CREATE ROLE terra_registry LOGIN PASSWORD %L', :'registry_password')
WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'terra_registry')
\gexec
SELECT format('ALTER ROLE terra_registry WITH LOGIN PASSWORD %L', :'registry_password')
WHERE EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'terra_registry')
\gexec

SELECT format('CREATE ROLE terra_reality LOGIN PASSWORD %L', :'reality_password')
WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'terra_reality')
\gexec
SELECT format('ALTER ROLE terra_reality WITH LOGIN PASSWORD %L', :'reality_password')
WHERE EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'terra_reality')
\gexec

SELECT format('CREATE ROLE terra_ro LOGIN PASSWORD %L', :'ro_password')
WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'terra_ro')
\gexec
SELECT format('ALTER ROLE terra_ro WITH LOGIN PASSWORD %L', :'ro_password')
WHERE EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'terra_ro')
\gexec

CREATE SCHEMA IF NOT EXISTS game AUTHORIZATION terra_migrate;
CREATE SCHEMA IF NOT EXISTS registry AUTHORIZATION terra_registry;

REVOKE ALL ON SCHEMA game FROM PUBLIC;
REVOKE ALL ON SCHEMA registry FROM PUBLIC;

GRANT USAGE ON SCHEMA game TO terra_app, terra_ro, terra_reality;
GRANT USAGE, CREATE ON SCHEMA registry TO terra_registry;
GRANT USAGE ON SCHEMA registry TO terra_app, terra_ro, terra_reality;

GRANT CONNECT ON DATABASE :"dbname" TO terra_migrate, terra_app, terra_registry, terra_reality, terra_ro;

-- sqlx records applied migrations in an unqualified `_sqlx_migrations` table.
-- On PostgreSQL 15+ the public schema is not creatable by PUBLIC, so the
-- migration role needs CREATE there. Its default path still prefers `game`.
GRANT CREATE ON SCHEMA public TO terra_migrate;
ALTER ROLE terra_migrate IN DATABASE :"dbname" SET search_path TO game, public;

-- terra_app: DML on future game tables, read on future registry tables.
-- terra_ro: read on both. T02 grants terra_ro on tables that already exist
-- and grants terra_reality its insert/update (and select) on the reality tables.
ALTER DEFAULT PRIVILEGES FOR ROLE terra_migrate IN SCHEMA game
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO terra_app;
ALTER DEFAULT PRIVILEGES FOR ROLE terra_migrate IN SCHEMA game
    GRANT USAGE, SELECT ON SEQUENCES TO terra_app;
ALTER DEFAULT PRIVILEGES FOR ROLE terra_migrate IN SCHEMA game
    GRANT SELECT ON TABLES TO terra_ro;
ALTER DEFAULT PRIVILEGES FOR ROLE terra_migrate IN SCHEMA game
    GRANT USAGE, SELECT ON SEQUENCES TO terra_ro;

ALTER DEFAULT PRIVILEGES FOR ROLE terra_registry IN SCHEMA registry
    GRANT SELECT ON TABLES TO terra_app, terra_ro, terra_reality;
ALTER DEFAULT PRIVILEGES FOR ROLE terra_registry IN SCHEMA registry
    GRANT USAGE, SELECT ON SEQUENCES TO terra_app, terra_ro, terra_reality;
SQL
