"""Postgres connections for the registry role."""

from __future__ import annotations

import os

import psycopg


def connect() -> psycopg.Connection:
    url = os.environ.get("DATABASE_URL", "")
    if not url:
        raise SystemExit("DATABASE_URL is required")
    return psycopg.connect(url, application_name="registry-import")


def upsert_meta(pairs: dict[str, str]) -> None:
    if not pairs:
        return
    with connect() as conn:
        with conn.cursor() as cur:
            cur.execute(
                """
                CREATE TABLE IF NOT EXISTS registry.import_meta (
                    key text PRIMARY KEY,
                    value text
                )
                """
            )
            cur.executemany(
                """
                INSERT INTO registry.import_meta (key, value)
                VALUES (%s, %s)
                ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value
                """,
                list(pairs.items()),
            )
