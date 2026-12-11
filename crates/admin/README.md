# terra-admin

Operator console for players, property, businesses, cities, the tick, config, and pipelines. Every mutation asks for a reason, can be previewed, and writes one `game.admin_audit` row in the same transaction.

The browser UI is `web/admin/`. Nginx serves it at `/admin/` and checks `GET /admin/_auth` before `/admin/api/` and `/admin/grafana/`.

## Create an operator

Passwords are argon2id with m=65536 KiB, t=3, p=1. The process refuses a weaker hash at startup.

```
printf '%s' 'a long passphrase' | terra-admin hash-password
```

The command reads stdin and prints a PHC string. Put it in `ADMIN_USERS`, which is not part of the config bundle:

```
ADMIN_USERS=ada:$argon2id$v=19$m=65536,t=3,p=1$...
```

Separate extra operators with `;`. Names cannot contain `:`.

```
ADMIN_USERS=ada:$argon2id$...;bo:$argon2id$...
```

## Rotate a password

Run `hash-password` again, replace that person's entry in `ADMIN_USERS`, and restart `terra-admin`. Existing Basic-auth successes are cached for five minutes, so the old password can still work until the cache entry expires or the process restarts. A successful login clears the lockout for that name and address.

Failed passwords lock the client address and the user name after six failures. The lock starts at one second and doubles, up to 15 minutes. The count is kept in memory and, for up to the bucket TTL, in the NATS KV bucket `locks` under `admin.fail.<ip>`.

`ADMIN_IP_ALLOWLIST` is an optional comma-separated list of CIDRs or single addresses. An empty list allows every address. Addresses outside the list receive 403.

## What an operator can do

The API is under `/admin/api/`. Mutations are `POST` and require:

- HTTP Basic authentication
- `X-Terra-CSRF: 1`
- `Idempotency-Key`
- a non-empty `reason` of at most 500 characters

`?preview=true` runs the same SQL and rolls the transaction back. The UI previews before it confirms. Destructive confirms also require typing the target's short id. Reusing an idempotency key returns the stored audit result.

Money moves only through `game.post_tx`. A balance adjustment uses kind `admin_adjustment` (a credit from `system:mint`, a debit to `system:burn`). A paid plot transfer uses `plot_p2p`. Bid refunds use `bid_refund`.

Pausing the tick writes KV key `admin.tick_paused` = `true` in the `config` bucket. Resume deletes that key. Config rollback and feature-flag changes publish a new bundle version to the same bucket and archive it at `s3://terra-private/config/bundles/<version>.json`.

## Metrics and alerts

`/metrics` listens on port 9100. Admin-only gauges:

- `terra_tick_lag_game_hours` — game time since the last done tick
- `terra_tick_jobs_failed` — failed tick rows in the last two days
- `terra_weather_manifest_age_seconds` — age of `wx/latest.json` (a missing object is a very large age)
- `terra_reality_snapshot_age_seconds` — age of the newest snapshot (no rows is a very large age, so the alert can fire)
- `terra_coin_supply_drift_over_bound` — 1 when the 24h supply move exceeds `features.sim_bounds.max_supply_drift_per_day`
- `terra_config_version`

Grafana alert rules post to `http://admin:8082/internal/alerts`. That path is not under `/admin/` and is only reachable on the container network. The process logs the alert names. When `ALERT_WEBHOOK_URL` is set, it forwards the body there. An empty URL means log only.

Audit rows are mirrored every six hours to `s3://terra-private/audit/YYYY/MM/DD.jsonl`.

## Observability in S3

Mimir, Loki, and Grafana start with `make obs` (`docker compose --profile obs up -d`). Nothing in that profile is a backup target:

- Mimir blocks are in `s3://terra-obs` under the prefix `mimir`. Ruler and alertmanager use `mimirruler` and `mimiralert` because Mimir will not share one prefix. The container disk is a WAL and a cache.
- Loki chunks and the TSDB index are in `s3://terra-obs` under `loki`. Retention is 30 days. The container disk is a WAL and a cache.
- Grafana is stateless. Datasources are Mimir (`uid` `mimir`), Loki (`uid` `loki`), and Postgres (`uid` `pg`, user `terra_ro`). Dashboards and alert rules are files under `deploy/local/grafana/provisioning/`.

The local Mimir block range is five minutes so objects show up quickly. Production should use the default two-hour range.

Alloy scrapes `:9100/metrics` on api, tick, rt, snapshot, and admin, plus the NATS and Postgres exporters, and remote-writes to Mimir. It tails Docker logs and pushes JSON `level` and `city_id` labels to Loki. The Kubernetes equivalent is commented in `deploy/local/obs/alloy.river`.

The compose file does not pass `-config.expand-env`, so the Mimir and Loki files hardcode the local Floci endpoint (`floci:4566`, path-style, key `test`). Production copies of those files must name the real bucket endpoint.

## Production

- Terminate HTTPS at the CDN or ingress. The binary does not redirect.
- Keep `ADMIN_USERS` and `ADMIN_IP_ALLOWLIST` in a Kubernetes Secret, not in the config bundle and not in the image.
- Restrict the admin ingress to the operator network as well as the allowlist.
- `terra_ro` is the only database role Grafana should use. `terra_app` is the role of this process. `game.admin_audit` is append-only for `terra_app`.
- Optional probe URLs, when the in-cluster DNS names differ: `ADMIN_API_HEALTH_URL`, `ADMIN_RT_HEALTH_URL`, `ADMIN_TICK_HEALTH_URL`, `ADMIN_SNAPSHOT_HEALTH_URL`.
- `CONFIG_DIR` (default `config`) is used only when the NATS config bucket has no bundle yet.
