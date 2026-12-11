"""Phase timings shared across the import steps."""

from __future__ import annotations

import json
import os
import time
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path

from registry_import.log import log

PHASES_PATH = Path(os.environ.get("REGISTRY_PHASES", "/tmp/registry-work/phases.json"))


def record(name: str, seconds: float) -> None:
    PHASES_PATH.parent.mkdir(parents=True, exist_ok=True)
    data: dict[str, float] = {}
    if PHASES_PATH.exists():
        data = json.loads(PHASES_PATH.read_text(encoding="utf-8"))
    data[name] = round(seconds, 3)
    PHASES_PATH.write_text(json.dumps(data), encoding="utf-8")


def load() -> dict[str, float]:
    if not PHASES_PATH.exists():
        return {}
    return json.loads(PHASES_PATH.read_text(encoding="utf-8"))


@contextmanager
def phase(name: str) -> Iterator[None]:
    log("phase_start", phase=name)
    started = time.perf_counter()
    try:
        yield
    except Exception as exc:
        seconds = round(time.perf_counter() - started, 3)
        record(name, seconds)
        log("phase_failed", phase=name, seconds=seconds, error=str(exc))
        raise
    else:
        seconds = round(time.perf_counter() - started, 3)
        record(name, seconds)
        log("phase_done", phase=name, seconds=seconds)
