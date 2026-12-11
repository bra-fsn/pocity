# 02 — Game database schema and migrations

**Wave:** 1.
**Depends on:** T01 (Postgres, roles, the `migrate` service).
**Owns:** `db/**`.

## Goal

Create the complete `game` schema from
[contracts/db.md](../../../reference/contracts/db.md) as sqlx-format migrations, including
the ledger posting function that guarantees money can never be created
or lost by accident.

## Spec

1. **Migrations** in `db/migrations/`, sqlx format
   (`<YYYYMMDDHHMMSS>_<name>.sql`, forward-only). Split them by area:
   `accounts`, `avatar`, `ledger`, `property`, `market`, `business`,
   `bank`, `cities`, `bond`, `civic`, `reality`, `ops`.
   - Use exactly the tables, columns and types in db.md.
   - Add `check` constraints for every enum column, matching the values
     in [contracts/domain.md](../../../reference/contracts/domain.md).
   - Add `check (a < b)` on `friendships`.
   - Use `geometry` columns with SRID 4326, and GIST indexes where noted.
2. **The ledger function** `game.post_tx(p_kind text, p_idem uuid,
   p_tick_hour timestamptz, p_city bigint, p_plot text, p_meta jsonb,
   p_accounts text[], p_amounts bigint[]) returns uuid`:
   - **Idempotent:** if `p_idem` is not null and a `ledger_tx` with that
     key exists, return its `tx_id` without doing anything. Use `insert
     … on conflict (idem_key) do nothing returning`, plus a re-select.
   - Validate that the arrays have the same length, 2 or more, and sum
     to 0. Otherwise raise `'unbalanced_tx'` (SQLSTATE `P0001`, the
     message being exactly the code).
   - Generate the `tx_id`. Use a UUIDv7 function written in plpgsql (an
     implementation is in the appendix), because Postgres 17 has no
     built-in one.
   - Insert the entries with line numbers from 1.
   - Upsert `game.balances` per account.
   - **For any account starting with `player:` or `escrow:`, if the
     resulting balance is below 0, raise `'insufficient_funds'`.** Lock
     the balance rows `for update` in a deterministic (sorted) account
     order, to avoid deadlocks.
   - It is `security definer`, owned by `terra_migrate`, with `execute`
     granted to `terra_app`. `terra_app` gets **no** direct
     insert/update/delete on `ledger_entries`, `ledger_tx` or `balances`.
3. **`game.coin_supply()`** returns `bigint`: the negated `system:mint`
   balance minus the `system:burn` balance (see domain.md).
4. **Housekeeping functions**, called by the tick:
   - `game.purge_old(now timestamptz)` deletes:
     - idempotency rows older than 48 h;
     - notifications older than 7 days;
     - `business_hourly` rows older than 35 days;
     - `city_hourly` rows older than 14 days, except those at hour 00
       UTC (kept as daily samples).
5. **Grants:**
   - `terra_app`: select, insert, update and delete on every `game`
     table except the ledger tables (`ledger_tx`, `ledger_entries`,
     `balances`), which are read-only to it;
   - `terra_app`: select on `registry.*`;
   - `terra_reality`: insert and update on `reality_snapshots` and
     `hazard_events`.
   - Default privileges so that future tables follow the same rules.
6. **Seed** `db/seed/dev.sql`, run manually with `make psql <
   db/seed/dev.sql`:
   - Two cities' `city_state` rows, Budapest and Pilisvörösvár. Look up
     their real relation IDs in the registry after T05 runs; until then
     use the placeholder IDs and document them.
   - A reality snapshot for `HU`, version 1, with realistic values in
     the shape from config.md.
   - No accounts. Accounts come only through the API.
7. **Tests** in `db/tests/*.sql`, run by `make test-db-sql` (from T01).
   Use plain SQL with `DO` blocks that `raise` on failure. Cover:
   - a balanced transaction;
   - an unbalanced transaction is rejected;
   - an overdraft on `player:` is rejected, while `system:mint` may go
     negative;
   - idempotency (the second call returns the same ID, and balances are
     unchanged);
   - a constraint check on an enum column.
8. `db/README.md` explains:
   - how to add a migration;
   - the ledger rules;
   - who may write which table.

## Acceptance

- `make init` (the migrate step) applies everything to a fresh database
  with no errors, and re-running it is a no-op.
- The SQL tests pass.
- As `terra_app`: `insert into game.ledger_entries …` fails with a
  permission error, and `select game.post_tx(…)` works.
- `\d game.*` matches db.md: every table and column is present, with
  matching types.

## Appendix: UUIDv7 in plpgsql

The function `game.uuid_v7()` takes the 48-bit Unix millisecond timestamp
plus random bits:
- `overlay(uuid_send(gen_random_uuid()) placing substring(int8send((extract(epoch from clock_timestamp())*1000)::bigint) from 3) from 1 for 6)`;
- then set the version nibble to 7 and the variant bits.

## Review amendments (binding; they override anything above)

- Include the **Additions** section of contracts/db.md: the columns
  `unit_no`, `failed_days`, `spent_day`, `spent_today`, `nudges_today`,
  `last_hint_day` and `budget_effects`; the partial unique index on
  rentals; and the grants for `terra_ro` and `terra_reality`.
- Accept the account prefix `deposit:` in `post_tx`'s non-negative check,
  alongside `player:` and `escrow:`.
- `activity` JSON uses `place_id`, not `place`.

- Add `game.holdings.frozen boolean not null default false`. The `admin_audit` table belongs to T25's own migration, not yours.
