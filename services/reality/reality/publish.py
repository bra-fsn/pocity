"""Core NATS publish. The EVENTS stream captures world.>."""

from __future__ import annotations

import asyncio
import json
from datetime import UTC, datetime
from typing import Any

import nats


def stamp(payload: dict[str, Any]) -> dict[str, Any]:
    body = dict(payload)
    body["ts"] = datetime.now(UTC).isoformat().replace("+00:00", "Z")
    return body


def publish_all(url: str, subject: str, payloads: list[dict[str, Any]]) -> None:
    if not payloads:
        return
    asyncio.run(_publish(url, subject, payloads))


async def _publish(url: str, subject: str, payloads: list[dict[str, Any]]) -> None:
    nc = await nats.connect(url, name="terrastead-reality", connect_timeout=10)
    try:
        for payload in payloads:
            await nc.publish(subject, json.dumps(stamp(payload)).encode("utf-8"))
        await nc.flush(timeout=10)
    finally:
        await nc.drain()
