"""Run osm2pgsql flex into the registry staging tables."""

from __future__ import annotations

import os
import re
import subprocess
from pathlib import Path

from registry_import.log import log
from registry_import.phases import phase

VERSION_RE = re.compile(r"(\d+)\.(\d+)\.(\d+)")
WORK = Path(os.environ.get("REGISTRY_WORK", "/tmp/registry-work"))
STYLE = Path(os.environ.get("REGISTRY_LUA", "/app/registry.lua"))


def osm2pgsql_version() -> str:
    try:
        out = subprocess.check_output(
            ["osm2pgsql", "--version"],
            text=True,
            stderr=subprocess.STDOUT,
        )
    except (subprocess.CalledProcessError, FileNotFoundError) as exc:
        raise SystemExit(f"osm2pgsql is not available: {exc}") from exc
    match = VERSION_RE.search(out)
    if not match:
        raise SystemExit("could not read the osm2pgsql version")
    major, minor, patch = (int(match.group(i)) for i in (1, 2, 3))
    if (major, minor) < (1, 11):
        raise SystemExit(f"osm2pgsql {major}.{minor}.{patch} is older than 1.11")
    return f"{major}.{minor}.{patch}"


def run_osm2pgsql() -> None:
    version = osm2pgsql_version()
    log("osm2pgsql_version", version=version)
    extract = Path((WORK / "extract.path").read_text(encoding="utf-8").strip())
    if not extract.is_file():
        raise SystemExit(f"extract is missing: {extract}")
    for name in ("PGHOST", "PGPORT", "PGUSER", "PGDATABASE", "PGPASSFILE"):
        if not os.environ.get(name):
            raise SystemExit(f"{name} is required")

    cmd = [
        "osm2pgsql",
        "--create",
        "--output=flex",
        "--style",
        str(STYLE),
        "--extra-attributes",
        "--slim",
        "--drop",
        "--middle-schema=registry",
        "--schema=registry",
        "--number-processes",
        os.environ.get("OSM2PGSQL_NUMPROC", "2"),
        "--cache",
        os.environ.get("OSM2PGSQL_CACHE", "512"),
        "--log-level=info",
        "-d",
        os.environ["PGDATABASE"],
        "-H",
        os.environ["PGHOST"],
        "-U",
        os.environ["PGUSER"],
        "-P",
        os.environ["PGPORT"],
    ]
    flat = os.environ.get("OSM_FLAT_NODES", "").strip()
    if flat:
        cmd.extend(["--flat-nodes", flat])
    cmd.append(str(extract))
    log("osm2pgsql_start", extract=str(extract), cache_mb=os.environ.get("OSM2PGSQL_CACHE", "512"))
    subprocess.run(cmd, check=True)
    log("osm2pgsql_done")


def main() -> None:
    with phase("osm2pgsql"):
        run_osm2pgsql()


if __name__ == "__main__":
    main()
