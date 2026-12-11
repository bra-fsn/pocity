# 17 — `terra-rt`: realtime gateway

**Wave:** 3.
**Depends on:** T04 and T10. It needs `accounts.session_ver` for auth.
**Owns:** `crates/rt/**`.

## Goal

Push live updates to browsers over WebSocket, with server-sent events as
the fallback. Updates come from NATS:
- the player's notifications and state changes;
- events for the cities the player is watching;
- world-wide hazard toasts.

The gateway is stateless and scales horizontally.

## Read first

- [contracts/events.md](../../../reference/contracts/events.md);
- [contracts/api.md](../../../reference/contracts/api.md): the auth cookie and JWT;
- the "Realtime gateway" component in
  [docs/explanation/architecture.md](../../../explanation/architecture.md).

## Spec

**Binary:** `terra-rt` (axum), serving at `/rt` behind the edge.

### Endpoints

- `GET /rt/ws`: the WebSocket upgrade.
- `GET /rt/sse`: SSE, server-to-client only; the client sends watches
  via `POST /rt/watch`.

### Auth

- Read the `terra_session` cookie and verify the JWT (same secret and
  claims as the API).
- Check `session_ver` against the DB, cached for 60 s.
- **Anonymous connections are allowed** (spectators). They get city
  watches and `world.*` broadcasts only.

### Protocol (JSON frames)

**Client → server:**
- `{"op":"watch","cities":[123,456]}` replaces the watched set. Max 9
  cities: the view and its neighbours.
- `{"op":"ping"}`.

**Server → client:**

| Frame | Source |
|---|---|
| `{"t":"notify","kind":…,"payload":…,"id":…}` | `player.<me>.notify` |
| `{"t":"state", …}` | `player.<me>.state` |
| `{"t":"city","city_id":…,"kind":…,"data":…}` | `city.<id>.event` for watched cities |
| `{"t":"tick","city_id":…,"hour":…,"metrics":{…}}` | `world.tick.done` for watched cities |
| `{"t":"hazard",…}` | `world.hazard.new`, broadcast |
| `{"t":"pong"}` | reply to `ping` |
| `{"t":"hello","conn_id":…,"account_id":…\|null,"config_version":…}` | on connect |

### NATS fan-out

- Use **one** core-NATS subscription per process on each of
  `player.*.notify`, `player.*.state`, `city.*.event`, `world.tick.done`
  and `world.hazard.new`.
- Route in process to local connections through
  `HashMap<AccountId, Vec<ConnTx>>` and `HashMap<CityId, Vec<ConnTx>>`,
  behind `tokio::sync::RwLock`. Never hold a lock across an `.await`;
  clone the senders out first.
- Use a plain subscription, not a JetStream consumer: the messages are
  best effort. Missed notifications are fetched through the API on
  reconnect: the client calls `/notifications?since=`.

### Back-pressure and limits

- Each connection has a bounded `mpsc` (256). If it fills, drop the
  connection with close code 1013, and the client reconnects.
- Per IP: max 10 connections. Per account: max 5.
- Ping every 25 s; close after 60 s of silence.
- Idle anonymous connections get a 2 h lifetime.

### Operations

- Graceful shutdown: send close frames, and drain for 10 s.
- Metrics on `:9100`: `terra_rt_connections`, plus messages routed and
  dropped.

## Tests

- **Unit:** routing tables add/remove; the watch-set replacement;
  overflow drops.
- **Integration** (`#[ignore]`; NATS):
  - connect two WebSocket clients, one authenticated and one anonymous;
  - publish `player.<id>.notify` and `city.<x>.event`;
  - assert delivery only to the right client.

## Acceptance

- In the browser, logged in, a bid placed from another account triggers
  an `outbid` frame within a second.
- Anonymous clients watching Budapest receive the `tick` frames for it
  every game hour.
- 2,000 idle test connections (from a small `tokio-tungstenite` load
  test in `crates/rt/examples/load.rs`) use less than 200 MB of RSS.

## Review amendments (binding; they override anything above)

- **SSE watch:** `POST /rt/watch {conn_id, cities}`, where `conn_id` comes
  from the SSE `hello` frame. It requires `X-Terra-CSRF: 1`, and the
  `conn_id` must belong to the same session (anonymous: the same IP).
- **The notify frame `id`** is the NATS payload's `id` (see events.md).
- **Acceptance** "a bid from another account" needs T12 (wave 4). Until
  then, publish a test `player.<id>.notify` with the `nats` CLI.
