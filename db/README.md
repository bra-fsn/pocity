# Game database

Schema `game` holds all game state. Schema `registry` is the read-only OSM
import (T05). Migrations are forward-only sqlx files in `db/migrations/`,
applied by the migrate service as `terra_migrate`.

Cluster init (T01) creates the roles, the extensions `postgis`, `citext` and
`pgcrypto`, and the two schemas. `game` is owned by `terra_migrate`.
`registry` is owned by `terra_registry`.

Money is integer centi-coins (`bigint`, 1 coin = 100). Every timestamp is
`timestamptz` (UTC). Every table has `created_at timestamptz not null default now()`.

## Adding a migration

1. Add a new file `db/migrations/<YYYYMMDDHHMMSS>_<area>.sql`. The timestamp
   must sort after every file already applied.
2. Put only the up migration in the file. There is no down section.
3. Do not edit a migration that has already been applied. sqlx checksums it.
   Add another file instead.
4. Apply with `make init` (the migrate service runs `sqlx migrate run`).
   Running it again is a no-op.

`terra_migrate` must be a member of `terra_registry` so the grants migration
can `set role terra_registry` and grant read access on that schema:

```sql
grant terra_registry to terra_migrate;
```

If registry tables are replaced later, re-apply the registry grants at the
bottom of `20261210120013_grants.sql` as `terra_registry`. Default privileges
cover tables `terra_registry` creates afterwards in the same schema:
`terra_app` and `terra_ro` get `select`. `registry.import_meta` is granted to
`terra_reality` when that table already exists at migrate time.

## Ledger rules

All coin movement goes through `game.post_tx(kind, idem_key, tick_hour, city_id, plot_id, meta, accounts, amounts)`.

- The two arrays have the same length, at least 2, and the amounts sum to 0.
  Otherwise the function raises `unbalanced_tx` (`P0001`).
- A positive amount credits the account. A negative amount debits it.
- A non-null `idem_key` that already exists returns that transaction and
  does not post again; a replay whose stored kind differs from the requested
  kind raises `idem_kind_mismatch` (`P0001`). A null key always posts a new
  transaction. `game.post_tx_ex` is the implementation and also returns
  whether the call inserted (`true`) or replayed (`false`); `post_tx` wraps it.
- `player:`, `escrow:` and `deposit:` balances cannot go below 0. The
  function raises `insufficient_funds` (`P0001`). `system:mint` and
  `system:burn` have no balance row (it would serialise every writer on one
  row); their totals are the `ledger_entries` lines. Minted coins debit
  `system:mint`, destroyed coins credit `system:burn`.
- Balance rows (player, escrow, deposit, treasury) are locked in sorted account order before they are updated.
- The function is `security definer`, owned by `terra_migrate`. `terra_app`
  may execute it and may not insert, update or delete `ledger_tx`,
  `ledger_entries` or `balances`.
- `game.coin_supply()` is the sum of every non-system balance, which equals
  minted minus burned because each transaction balances. Moving coins between `player:` and
  `deposit:` does not change the supply.
- Transaction ids come from `game.uuid_v7()`.

`game.purge_old(now)` deletes idempotency rows older than 48 hours,
notifications older than 7 days, `business_hourly` rows older than 35 days,
and `city_hourly` rows older than 14 days. City samples whose hour is 00:00
UTC are kept.

Account text forms: `player:<uuid>`, `escrow:<uuid>`, `deposit:<uuid>`,
`treasury:<city_id>`, `system:mint`, `system:burn`.

Avatar `activity` JSON uses `place_id`.

## Who may write which table

| Role | Rights |
|---|---|
| `terra_migrate` | Owns `game`. Applies migrations. Runs `post_tx` as its owner. |
| `terra_app` | `select`, `insert`, `update`, `delete` on every `game` table except the ledger tables and `_sqlx_migrations`, which are `select` only. `select` on `registry`. Executes `post_tx`, `coin_supply`, `purge_old` and `uuid_v7`. |
| `terra_ro` | `select` on `game` and `registry`. Executes `coin_supply`. |
| `terra_reality` | `select`, `insert`, `update` on `reality_snapshots` and `hazard_events`. `select` on `registry.import_meta` once that table exists. |
| `terra_registry` | Owns `registry` (T05). |

Future tables created by `terra_migrate` in `game` get the same `terra_app`
DML and `terra_ro` select grants. A new ledger table needs an explicit
revoke. Future tables created by `terra_registry` in `registry` get
`select` for `terra_app` and `terra_ro`.

`city_id` columns are not foreign keys. The API creates `city_state` on
demand before it writes a city. Account ids, listing plots, auction bids
and the child rows of businesses, proposals and elections are foreign keys.

## Seed

```sh
make psql < db/seed/dev.sql
```

This inserts example `city_state` rows for Budapest (OSM relation `37244`,
admin_level 6) and Pilisvörösvár (OSM relation `215943`, admin_level 8),
plus an HU reality snapshot at version 1. Confirm the ids against
`registry.cities` after T05. The file does not create accounts. Running it
again does not overwrite existing rows.

Tax and vacancy figures are the config defaults: property tax `0.006`,
sales tax `0.08`, inactivity `5`, vacancy `0.05`.

## Tests

`make test-db-sql` runs every `db/tests/*.sql` as `terra_migrate`, inside a
transaction that is rolled back. The files use `DO` blocks and raise on
failure. They cover a balanced post, a rejected unbalanced post, overdrafts
on `player:`, `escrow:` and `deposit:` (while `system:mint` has no balance to overdraw),
idempotency, enum and friendship checks, the rental unit index, retention,
and the role grants.
