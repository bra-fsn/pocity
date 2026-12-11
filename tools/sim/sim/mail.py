"""Pull the magic-link token out of a Mailpit message. No API backdoor."""

from __future__ import annotations

import asyncio
import html
import re
from typing import Any

from sim.api import TerraClient

_TOKEN = re.compile(r"[?&]token=([A-Za-z0-9._~%-]+)")


def extract_token(body: str) -> str | None:
    if not body:
        return None
    match = _TOKEN.search(html.unescape(body))
    if not match:
        return None
    return match.group(1)


def _addresses(message: dict[str, Any]) -> set[str]:
    found: set[str] = set()
    for key in ("To", "to", "Cc", "Bcc"):
        raw = message.get(key)
        if isinstance(raw, list):
            for item in raw:
                if isinstance(item, dict):
                    addr = item.get("Address") or item.get("address") or ""
                    if addr:
                        found.add(str(addr).lower())
                elif isinstance(item, str):
                    found.add(item.lower())
        elif isinstance(raw, str):
            found.add(raw.lower())
    return found


async def wait_for_token(client: TerraClient, email: str, *, timeout: float = 20.0) -> str:
    """Poll Mailpit until the sign-in message for `email` contains a token."""
    target = email.lower()
    loop = asyncio.get_running_loop()
    deadline = loop.time() + timeout
    while True:
        messages = await client.mail_messages()
        for message in messages:
            if target not in _addresses(message):
                continue
            message_id = str(message.get("ID") or message.get("id") or "")
            if not message_id:
                continue
            full = await client.mail_message(message_id)
            blob = "\n".join(
                str(full.get(key) or "")
                for key in ("Text", "HTML", "text", "html", "Snippet", "snippet")
            )
            token = extract_token(blob)
            if token:
                return token
        if loop.time() >= deadline:
            break
        await asyncio.sleep(0.05)
    raise TimeoutError("magic-link token was not in the mailbox")
