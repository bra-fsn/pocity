# Reference

## Contracts

The fixed contracts every plan implements against: IDs, tables, endpoints,
JSON shapes, NATS subjects, S3 keys and config keys. Each file ends with an
"Additions" section that is as binding as the rest. Do not change a contract
inside a plan; raise a contract change request in the plan's report.

- [contracts/domain.md](contracts/domain.md) — IDs, money, domain types and enums
- [contracts/config.md](contracts/config.md) — the config bundle and its keys
- [contracts/db.md](contracts/db.md) — schema `game`, tables, ledger
- [contracts/api.md](contracts/api.md) — HTTP endpoints and JSON shapes
- [contracts/events.md](contracts/events.md) — NATS subjects, events, metrics
- [contracts/storage.md](contracts/storage.md) — S3 buckets and keys
- [contracts/client.md](contracts/client.md) — client modules and interfaces
