"""JSON lines on stderr. Tokens, cookies and emails are never logged."""

from __future__ import annotations

import json
import sys
from datetime import UTC, datetime
from typing import Any


def log(level: str, msg: str, **fields: Any) -> None:
    rec: dict[str, Any] = {
        "ts": datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "level": level,
        "msg": msg,
    }
    for key, value in fields.items():
        if key in {"email", "token", "cookie", "authorization"}:
            continue
        rec[key] = value
    sys.stderr.write(json.dumps(rec, default=str) + "\n")
    sys.stderr.flush()


def info(msg: str, **fields: Any) -> None:
    log("info", msg, **fields)


def warning(msg: str, **fields: Any) -> None:
    log("warning", msg, **fields)


def error(msg: str, **fields: Any) -> None:
    log("error", msg, **fields)
