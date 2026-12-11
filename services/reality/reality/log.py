"""JSON lines on stdout. Never include secrets."""

from __future__ import annotations

import json
import sys
from datetime import UTC, datetime
from typing import Any


def emit(level: str, msg: str, **fields: Any) -> None:
    record: dict[str, Any] = {
        "ts": datetime.now(UTC).isoformat().replace("+00:00", "Z"),
        "level": level,
        "msg": msg,
    }
    for key, value in fields.items():
        if key in {"password", "secret", "map_key", "authorization", "database_url"}:
            continue
        record[key] = value
    sys.stdout.write(json.dumps(record, default=_json_default, separators=(",", ":")) + "\n")
    sys.stdout.flush()


def info(msg: str, **fields: Any) -> None:
    emit("info", msg, **fields)


def warning(msg: str, **fields: Any) -> None:
    emit("warning", msg, **fields)


def error(msg: str, **fields: Any) -> None:
    emit("error", msg, **fields)


def _json_default(value: Any) -> Any:
    if isinstance(value, set):
        return sorted(value)
    return str(value)
