"""Writes game.reality_snapshots and game.hazard_events. Reads the registry bbox."""

from __future__ import annotations

from datetime import datetime
from typing import Any

import psycopg
from psycopg.types.json import Jsonb

from reality.geo import BBox
from reality.log import info


class Database:
    def __init__(self, url: str) -> None:
        self._conn = psycopg.connect(url, autocommit=False)

    def close(self) -> None:
        self._conn.close()

    def __enter__(self) -> Database:
        return self

    def __exit__(self, *exc: object) -> None:
        self.close()

    def latest_snapshots(self) -> dict[str, tuple[int, dict[str, Any]]]:
        rows = self._conn.execute(
            """
            select country::text, version, data
            from game.reality_snapshots
            where (country, version) in (
                select country, max(version)
                from game.reality_snapshots
                group by country
            )
            """
        ).fetchall()
        out: dict[str, tuple[int, dict[str, Any]]] = {}
        for country, version, data in rows:
            out[str(country).strip()] = (int(version), dict(data))
        return out

    def insert_snapshots(
        self, rows: list[tuple[str, int, datetime, dict[str, Any]]]
    ) -> None:
        if not rows:
            return
        with self._conn.cursor() as cur:
            cur.executemany(
                """
                insert into game.reality_snapshots (country, version, effective_at, data)
                values (%s, %s, %s, %s)
                """,
                [
                    (country, version, effective_at, Jsonb(data))
                    for country, version, effective_at, data in rows
                ],
            )
        self._conn.commit()

    def rollback(self) -> None:
        self._conn.rollback()

    def import_bbox(self) -> BBox | None:
        try:
            row = self._conn.execute(
                "select value from registry.import_meta where key = %s",
                ("bbox",),
            ).fetchone()
        except psycopg.Error:
            self._conn.rollback()
            return None
        if row is None or row[0] is None:
            return None
        parts = [piece.strip() for piece in str(row[0]).split(",")]
        if len(parts) != 4:
            info("import_meta_bbox_unparsed", value=str(row[0]))
            return None
        west, south, east, north = (float(part) for part in parts)
        return (west, south, east, north)

    def existing_event_ids(self, event_ids: list[str]) -> set[str]:
        if not event_ids:
            return set()
        rows = self._conn.execute(
            "select event_id from game.hazard_events where event_id = any(%s)",
            (event_ids,),
        ).fetchall()
        return {str(row[0]) for row in rows}

    def upsert_hazards(
        self,
        rows: list[tuple[str, str, float, str, datetime, dict[str, Any]]],
    ) -> None:
        if not rows:
            return
        with self._conn.cursor() as cur:
            cur.executemany(
                """
                insert into game.hazard_events
                    (event_id, kind, severity, geom, starts_at, source)
                values (
                    %s, %s, %s,
                    public.ST_SetSRID(public.ST_GeomFromGeoJSON(%s), 4326),
                    %s, %s
                )
                on conflict (event_id) do update set
                    kind = excluded.kind,
                    severity = excluded.severity,
                    geom = excluded.geom,
                    starts_at = excluded.starts_at,
                    source = excluded.source
                """,
                [
                    (event_id, kind, severity, geom_json, starts_at, Jsonb(source))
                    for event_id, kind, severity, geom_json, starts_at, source in rows
                ],
            )
        self._conn.commit()
