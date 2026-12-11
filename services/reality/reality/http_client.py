"""Bulk HTTP downloads with retries. 403 and 404 are not retried."""

from __future__ import annotations

import random
import time
from datetime import UTC, datetime
from email.utils import parsedate_to_datetime
from typing import Any

import httpx

from reality.log import warning

USER_AGENT = "terrastead-reality/1 (economy and hazard ingest)"
TIMEOUT = httpx.Timeout(120.0, connect=20.0)


class FetchError(Exception):
    def __init__(self, url: str, status: int | None, detail: str) -> None:
        super().__init__(detail)
        self.url = url
        self.status = status


def get_bytes(
    client: httpx.Client,
    url: str,
    *,
    attempts: int = 4,
    timeout: float | None = None,
) -> bytes:
    last: Exception | None = None
    for attempt in range(attempts):
        try:
            response = client.get(url, timeout=timeout)
        except httpx.HTTPError as exc:
            last = exc
            _sleep(attempt)
            continue
        if response.status_code in {403, 404}:
            raise FetchError(url, response.status_code, f"http {response.status_code} for {url}")
        if response.status_code == 429 or response.status_code >= 500:
            last = FetchError(url, response.status_code, f"http {response.status_code} for {url}")
            _sleep(attempt, retry_after(response.headers.get("Retry-After")))
            continue
        if response.status_code >= 400:
            raise FetchError(url, response.status_code, f"http {response.status_code} for {url}")
        return response.content
    raise FetchError(url, None, f"fetch failed for {url}: {last}")


def open_client() -> httpx.Client:
    return httpx.Client(
        headers={"User-Agent": USER_AGENT, "Accept": "*/*"},
        timeout=TIMEOUT,
        follow_redirects=True,
    )


def retry_after(value: str | None, cap: float = 120.0) -> float | None:
    """Seconds from a Retry-After header (delta-seconds or an HTTP date)."""
    if not value:
        return None
    value = value.strip()
    try:
        seconds = float(value)
    except ValueError:
        try:
            when = parsedate_to_datetime(value)
        except (TypeError, ValueError):
            return None
        seconds = (when - datetime.now(when.tzinfo or UTC)).total_seconds()
    return max(0.0, min(cap, seconds))


def _sleep(attempt: int, server_delay: float | None = None) -> None:
    delay = min(8.0, 1.5 * (2**attempt))
    if server_delay is not None:
        delay = max(delay, server_delay)
    delay += random.uniform(0.0, 0.25 * delay)  # jitter
    warning("http_retry", attempt=attempt + 1, sleep_s=delay)
    time.sleep(delay)


def client_or(existing: Any) -> tuple[httpx.Client, bool]:
    if existing is not None:
        return existing, False
    return open_client(), True
