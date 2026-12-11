"""Indexes are already in place. Analyze, grant, and report."""

from __future__ import annotations

import json
from datetime import datetime, timezone

from registry_import.db import connect
from registry_import.log import log
from registry_import.phases import load, phase

CLEANUP = (
    "ALTER TABLE registry.buildings DROP COLUMN IF EXISTS in_water",
    """
    DO $$
    DECLARE
        leftover record;
        fn record;
    BEGIN
        FOR leftover IN
            SELECT tablename
            FROM pg_tables
            WHERE schemaname = 'registry'
              AND tablename NOT IN ('cities', 'buildings', 'pois', 'import_meta')
        LOOP
            EXECUTE format('DROP TABLE IF EXISTS registry.%I CASCADE', leftover.tablename);
        END LOOP;

        FOR fn IN
            SELECT p.oid::regprocedure AS signature
            FROM pg_proc AS p
            JOIN pg_namespace AS n ON n.oid = p.pronamespace
            WHERE n.nspname = 'registry'
              AND p.proname LIKE 'osm2pgsql%'
        LOOP
            EXECUTE format('DROP FUNCTION IF EXISTS %s CASCADE', fn.signature);
        END LOOP;
    END $$
    """,
    "GRANT SELECT ON ALL TABLES IN SCHEMA registry TO terra_app, terra_ro",
    "GRANT SELECT ON registry.import_meta TO terra_reality",
    "ANALYZE registry.cities, registry.buildings, registry.pois, registry.import_meta",
)

COUNTS = """
SELECT
    (SELECT count(*) FROM registry.buildings),
    (SELECT count(*) FROM registry.buildings WHERE category IS NOT NULL),
    (SELECT count(*) FROM registry.buildings WHERE kind = 'civic'),
    (SELECT count(*) FROM registry.pois WHERE plot_id IS NOT NULL),
    (SELECT count(*) FROM registry.pois WHERE plot_id IS NULL),
    (SELECT count(*) FROM registry.cities),
    (SELECT count(*) FROM registry.buildings WHERE city_id IS NULL)
"""


def apply() -> dict[str, int]:
    built_at = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    with connect() as conn:
        with conn.cursor() as cur:
            for statement in CLEANUP:
                cur.execute(statement)
            cur.execute(COUNTS)
            row = cur.fetchone()
            if row is None:
                raise SystemExit("count query returned no row")
            stats = {
                "buildings": int(row[0]),
                "buildings_with_category": int(row[1]),
                "civic_buildings": int(row[2]),
                "pois_matched": int(row[3]),
                "pois_unmatched": int(row[4]),
                "cities": int(row[5]),
                "buildings_without_city": int(row[6]),
            }
            pairs = {key: str(value) for key, value in stats.items()}
            pairs["built_at"] = built_at
            cur.executemany(
                """
                INSERT INTO registry.import_meta (key, value)
                VALUES (%s, %s)
                ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value
                """,
                list(pairs.items()),
            )
    return stats


def main() -> None:
    with phase("indexes"):
        stats = apply()
    phases = load()
    with connect() as conn:
        with conn.cursor() as cur:
            cur.execute(
                """
                INSERT INTO registry.import_meta (key, value)
                VALUES ('phases', %s)
                ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value
                """,
                (json.dumps(phases),),
            )
    log("summary", **stats, phases=phases)


if __name__ == "__main__":
    main()
