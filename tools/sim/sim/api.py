"""HTTP client for the player API, Mailpit, snapshots and Prometheus text."""

from __future__ import annotations

import asyncio
from dataclasses import dataclass
from typing import Any

import httpx

from sim import log


class ApiError(Exception):
    def __init__(
        self, status: int, code: str, key: str = "", params: dict[str, Any] | None = None
    ) -> None:
        self.status = status
        self.code = code
        self.key = key
        self.params = params or {}
        super().__init__(f"{status} {code}")


@dataclass
class Health:
    status: str
    config_version: int
    acceleration: float
    epoch_raw: str
    db: str = ""
    nats: str = ""


@dataclass
class Counters:
    mutate: int = 0
    read: int = 0


class TokenBucket:
    def __init__(self, rate: float, burst: float, *, paced: bool) -> None:
        self.rate = rate
        self.burst = burst
        self.paced = paced
        self.tokens = burst
        self.updated = 0.0

    async def acquire(self) -> None:
        if not self.paced:
            return
        while True:
            now = asyncio.get_event_loop().time()
            if self.updated <= 0:
                self.updated = now
            elapsed = now - self.updated
            self.updated = now
            self.tokens = min(self.burst, self.tokens + elapsed * self.rate)
            if self.tokens >= 1:
                self.tokens -= 1
                return
            wait = (1 - self.tokens) / self.rate if self.rate > 0 else 0.05
            await asyncio.sleep(max(wait, 0.001))


class TerraClient:
    """One shared client. Cookies are sent per bot and never kept in the jar."""

    def __init__(
        self,
        api_base: str,
        mail_base: str,
        world_base: str,
        metrics_url: str,
        *,
        mutate_per_s: float = 2,
        mutate_burst: float = 10,
        read_per_s: float = 30,
        paced: bool = True,
    ) -> None:
        self.api_base = api_base.rstrip("/")
        self.mail_base = mail_base.rstrip("/")
        self.world_base = world_base.rstrip("/")
        self.metrics_url = metrics_url
        self.counters = Counters()
        self._mutate = TokenBucket(mutate_per_s, mutate_burst, paced=paced)
        self._read = TokenBucket(read_per_s, read_per_s, paced=paced)
        self._lock = asyncio.Lock()
        self._client = httpx.AsyncClient(timeout=httpx.Timeout(30.0), follow_redirects=False)
        self.closed = False

    async def aclose(self) -> None:
        if not self.closed:
            self.closed = True
            await self._client.aclose()

    async def request(
        self,
        method: str,
        url: str,
        *,
        cookie: str | None = None,
        json_body: dict[str, Any] | None = None,
        mutate: bool = False,
        idem_key: str | None = None,
        params: dict[str, Any] | None = None,
        accept_status: set[int] | None = None,
    ) -> Any:
        if mutate:
            await self._mutate.acquire()
            self.counters.mutate += 1
        else:
            await self._read.acquire()
            self.counters.read += 1
        headers = {"Accept": "application/json", "User-Agent": "terrastead-sim"}
        if cookie:
            headers["Cookie"] = f"terra_session={cookie}"
        if mutate:
            headers["X-Terra-CSRF"] = "1"
            if idem_key:
                headers["Idempotency-Key"] = idem_key
        last_error: Exception | None = None
        for attempt in range(4):
            try:
                async with self._lock:
                    self._client.cookies.clear()
                    response = await self._client.request(
                        method, url, headers=headers, json=json_body, params=params
                    )
                    set_cookie = _session_cookie(response)
                    self._client.cookies.clear()
                if response.status_code == 429 and attempt < 3:
                    retry = float(response.headers.get("Retry-After", "1") or 1)
                    await asyncio.sleep(min(retry, 5))
                    continue
                if response.status_code >= 400 and (
                    accept_status is None or response.status_code not in accept_status
                ):
                    raise _error_from(response)
                body: Any
                if response.status_code == 204 or not response.content:
                    body = None
                elif "json" in response.headers.get("content-type", "") or _looks_json(
                    response.content
                ):
                    body = response.json()
                else:
                    body = response.text
                return body, set_cookie, response.status_code
            except httpx.TransportError as exc:
                last_error = exc
                await asyncio.sleep(0.05 * (attempt + 1))
        raise ApiError(0, "network", params={"reason": str(last_error) if last_error else ""})

    async def health(self) -> Health:
        url = f"{self.api_base}/health"
        body, _, status = await self.request("GET", url)
        if status == 404:
            origin = self.api_base.split("/api/")[0]
            body, _, _status = await self.request("GET", f"{origin}/health")
        if not isinstance(body, dict):
            raise ApiError(502, "bad_health")
        clock = body.get("clock") or {}
        return Health(
            status=str(body.get("status", "")),
            config_version=int(body.get("config_version") or 0),
            acceleration=float(clock["acceleration"]),
            epoch_raw=str(clock.get("epoch", "")),
            db=str(body.get("db", "")),
            nats=str(body.get("nats", "")),
        )

    async def get(self, path: str, cookie: str | None = None, **params: Any) -> Any:
        query = {key: value for key, value in params.items() if value is not None}
        body, _cookie, _status = await self.request(
            "GET", f"{self.api_base}{path}", cookie=cookie, params=query or None
        )
        return body

    async def mutate(
        self,
        method: str,
        path: str,
        cookie: str | None,
        json_body: dict[str, Any] | None,
        idem_key: str,
    ) -> Any:
        body, cookie_out, _status = await self.request(
            method,
            f"{self.api_base}{path}",
            cookie=cookie,
            json_body=json_body,
            mutate=True,
            idem_key=idem_key,
        )
        return body, cookie_out

    async def callback(self, token: str) -> str:
        _body, cookie, status = await self.request(
            "GET", f"{self.api_base}/auth/callback", params={"token": token}
        )
        if status >= 400 or not cookie:
            raise ApiError(status, "callback")
        return cookie

    async def world_json(self, path: str) -> Any:
        body, _cookie, status = await self.request("GET", f"{self.world_base}{path}")
        if status >= 400:
            return None
        return body

    async def metrics_text(self) -> str:
        body, _cookie, status = await self.request("GET", self.metrics_url)
        if status >= 400 or not isinstance(body, str):
            return ""
        return body

    async def mail_messages(self) -> list[dict[str, Any]]:
        body, _cookie, _status = await self.request("GET", f"{self.mail_base}/api/v1/messages")
        if isinstance(body, dict):
            messages = body.get("messages") or []
            return [item for item in messages if isinstance(item, dict)]
        return []

    async def mail_message(self, message_id: str) -> dict[str, Any]:
        body, _cookie, _status = await self.request(
            "GET", f"{self.mail_base}/api/v1/message/{message_id}"
        )
        return body if isinstance(body, dict) else {}


def _looks_json(content: bytes) -> bool:
    stripped = content.lstrip()
    return stripped.startswith(b"{") or stripped.startswith(b"[")


def _session_cookie(response: httpx.Response) -> str | None:
    raw_list = (
        response.headers.get_list("set-cookie") if hasattr(response.headers, "get_list") else []
    )
    if not raw_list:
        single = response.headers.get("set-cookie")
        raw_list = [single] if single else []
    for raw in raw_list:
        for part in raw.split(";"):
            part = part.strip()
            if part.startswith("terra_session="):
                return part.split("=", 1)[1]
    return response.cookies.get("terra_session")


def _error_from(response: httpx.Response) -> ApiError:
    code = "http"
    key = ""
    params: dict[str, Any] = {}
    try:
        body = response.json()
    except Exception:
        body = None
    if isinstance(body, dict):
        err = body.get("error") or {}
        if isinstance(err, dict):
            code = str(err.get("code") or code)
            key = str(err.get("key") or "")
            raw_params = err.get("params") or {}
            if isinstance(raw_params, dict):
                params = raw_params
    return ApiError(response.status_code, code, key, params)


def parse_supply(text: str) -> int | None:
    for line in text.splitlines():
        if not line or line.startswith("#"):
            continue
        if line.startswith("terra_coin_supply_centi"):
            parts = line.split()
            if len(parts) >= 2:
                try:
                    return int(float(parts[-1]))
                except ValueError:
                    return None
    return None


@dataclass
class Session:
    cookie: str | None = None
    account_id: str | None = None
    seq: int = 0
    namespace: str = ""

    def next_key(self) -> str:
        import uuid

        self.seq += 1
        return str(uuid.uuid5(uuid.NAMESPACE_URL, f"{self.namespace}:{self.seq}"))


def note_api_error(exc: ApiError) -> None:
    log.warning("api error", status=exc.status, code=exc.code)
