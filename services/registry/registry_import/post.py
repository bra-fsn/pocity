"""Load timezone polygons and category maps, then run post.sql."""

from __future__ import annotations

import os
import subprocess
from pathlib import Path

import psycopg
from psycopg import sql

from registry_import.categories import load_category_rows
from registry_import.civic import CIVIC_TAGS
from registry_import.db import connect, upsert_meta
from registry_import.log import log
from registry_import.phases import phase

WORK = Path(os.environ.get("REGISTRY_WORK", "/tmp/registry-work"))
SQL = Path(os.environ.get("REGISTRY_POST_SQL", "/app/post.sql"))


def load_timezones() -> None:
    gpkg = os.environ.get("TZ_GPKG", "/usr/share/terrastead/timezones.gpkg")
    if not Path(gpkg).is_file():
        raise SystemExit(f"timezone dataset is missing: {gpkg}")
    for name in ("PGHOST", "PGPORT", "PGUSER", "PGDATABASE"):
        if not os.environ.get(name):
            raise SystemExit(f"{name} is required")
    pg = (
        f"host={os.environ['PGHOST']} port={os.environ['PGPORT']} "
        f"dbname={os.environ['PGDATABASE']} user={os.environ['PGUSER']}"
    )
    cmd = [
        "ogr2ogr",
        "-f",
        "PostgreSQL",
        f"PG:{pg}",
        gpkg,
        "-nln",
        "_tz",
        "-lco",
        "SCHEMA=registry",
        "-lco",
        "GEOMETRY_NAME=geom",
        "-lco",
        "FID=fid",
        "-nlt",
        "PROMOTE_TO_MULTI",
        "-overwrite",
    ]
    log("tz_load_start", version=os.environ.get("TZ_BOUNDARY_VERSION", ""), gpkg=gpkg)
    # ogr2ogr -overwrite looks the layer up without the schema and then fails
    # with "already exists", so a re-run (or a retry after a failed post phase)
    # needs the table gone first.
    with connect() as conn:
        conn.execute("DROP TABLE IF EXISTS registry._tz")
    subprocess.run(cmd, check=True)
    with connect() as conn:
        with conn.cursor() as cur:
            _ensure_tz_table(cur)
    log("tz_load_done")


def _tz_columns(cur: psycopg.Cursor) -> set[str]:
    cur.execute(
        """
        SELECT column_name
        FROM information_schema.columns
        WHERE table_schema = 'registry' AND table_name = '_tz'
        """
    )
    return {row[0] for row in cur.fetchall()}


def _ensure_tz_table(cur: psycopg.Cursor) -> None:
    """Point registry._tz at the layer ogr2ogr just wrote."""
    columns = _tz_columns(cur)
    if not columns:
        cur.execute(
            """
            SELECT n.nspname, c.relname
            FROM pg_class AS c
            JOIN pg_namespace AS n ON n.oid = c.relnamespace
            JOIN pg_attribute AS a ON a.attrelid = c.oid
            WHERE c.relkind = 'r'
              AND n.nspname IN ('registry', 'public')
              AND a.attname = 'tzid'
              AND NOT a.attisdropped
            """
        )
        found = cur.fetchall()
        if found:
            schema, name = found[0]
            if schema != "registry":
                cur.execute(
                    sql.SQL("ALTER TABLE {}.{} SET SCHEMA registry").format(
                        sql.Identifier(schema),
                        sql.Identifier(name),
                    )
                )
            if name != "_tz":
                cur.execute(
                    sql.SQL("ALTER TABLE registry.{} RENAME TO _tz").format(sql.Identifier(name))
                )
            columns = _tz_columns(cur)
    if not columns:
        raise SystemExit("timezone load did not create registry._tz")
    if "geom" not in columns and "wkb_geometry" in columns:
        cur.execute("ALTER TABLE registry._tz RENAME COLUMN wkb_geometry TO geom")
        columns.add("geom")
    if "geom" not in columns or "tzid" not in columns:
        raise SystemExit(f"timezone table columns are {sorted(columns)}")


def load_maps() -> None:
    categories = load_category_rows()
    with connect() as conn:
        with conn.cursor() as cur:
            cur.execute("DROP TABLE IF EXISTS registry._cat_map")
            cur.execute("DROP TABLE IF EXISTS registry._civic_map")
            cur.execute(
                """
                CREATE TABLE registry._cat_map (
                    osm_key text NOT NULL,
                    osm_value text NOT NULL,
                    category text NOT NULL,
                    PRIMARY KEY (osm_key, osm_value)
                )
                """
            )
            cur.execute(
                """
                CREATE TABLE registry._civic_map (
                    osm_key text NOT NULL,
                    osm_value text NOT NULL,
                    civic_kind text NOT NULL,
                    PRIMARY KEY (osm_key, osm_value)
                )
                """
            )
            cur.executemany(
                """
                INSERT INTO registry._cat_map (osm_key, osm_value, category)
                VALUES (%s, %s, %s)
                """,
                categories,
            )
            cur.executemany(
                """
                INSERT INTO registry._civic_map (osm_key, osm_value, civic_kind)
                VALUES (%s, %s, %s)
                """,
                list(CIVIC_TAGS),
            )
    log("maps_loaded", categories=len(categories), civic=len(CIVIC_TAGS))


def run_post_sql() -> None:
    subprocess.run(
        ["psql", "-v", "ON_ERROR_STOP=1", "-q", "-f", str(SQL)],
        check=True,
    )
    upsert_meta(
        {
            "extract": os.environ.get("OSM_EXTRACT_NAME", "extract"),
            "extract_url": os.environ.get("OSM_EXTRACT_URL", ""),
            "md5": (WORK / "extract.md5").read_text(encoding="utf-8").strip(),
            "osm_timestamp": (WORK / "osm_timestamp.txt").read_text(encoding="utf-8").strip(),
        }
    )


def main() -> None:
    with phase("post"):
        load_timezones()
        load_maps()
        run_post_sql()
        with connect() as conn:
            with conn.cursor() as cur:
                cur.execute(
                    """
                    SELECT name, admin_level, country, tz
                    FROM registry.cities
                    ORDER BY name
                    """
                )
                cities = [
                    {
                        "name": name,
                        "admin_level": level,
                        "country": country.strip() if isinstance(country, str) else country,
                        "tz": tz,
                    }
                    for name, level, country, tz in cur.fetchall()
                ]
        shown = cities if len(cities) <= 30 else cities[:30]
        log("post_cities", count=len(cities), cities=shown)


if __name__ == "__main__":
    main()
