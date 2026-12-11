"""JSON lines on stdout."""

from __future__ import annotations

import json
from datetime import datetime, timezone
from typing import Any


def log(event: str, **fields: Any) -> None:
    record = {
        "ts": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "event": event,
        **fields,
    }
    print(json.dumps(record, ensure_ascii=False, default=str), flush=True)
