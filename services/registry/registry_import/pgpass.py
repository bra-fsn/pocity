"""Libpq connection settings from DATABASE_URL, without printing the password."""

from __future__ import annotations

import os
import stat
from pathlib import Path
from urllib.parse import unquote, urlparse


def write_pgpass() -> None:
    """Write pgpass and print shell assignments for PGHOST and friends."""
    raw = os.environ.get("DATABASE_URL", "")
    if not raw:
        raise SystemExit("DATABASE_URL is required")
    parsed = urlparse(raw)
    if parsed.scheme not in ("postgres", "postgresql"):
        raise SystemExit("DATABASE_URL must be a postgres URL")
    host = parsed.hostname or "localhost"
    port = parsed.port or 5432
    user = unquote(parsed.username or "")
    password = unquote(parsed.password or "")
    database = parsed.path.lstrip("/")
    if not user or not database:
        raise SystemExit("DATABASE_URL is missing a user or database name")

    work = Path(os.environ.get("REGISTRY_WORK", "/tmp/registry-work"))
    work.mkdir(parents=True, exist_ok=True)
    path = work / "pgpass"
    escaped = password.replace("\\", "\\\\").replace(":", "\\:")
    path.write_text(f"{host}:{port}:{database}:{user}:{escaped}\n", encoding="utf-8")
    path.chmod(stat.S_IRUSR | stat.S_IWUSR)

    # Sourced by run.sh. The password stays in the pgpass file.
    print(f"export PGHOST={host}")
    print(f"export PGPORT={port}")
    print(f"export PGUSER={user}")
    print(f"export PGDATABASE={database}")
    print(f"export PGPASSFILE={path}")


if __name__ == "__main__":
    write_pgpass()
