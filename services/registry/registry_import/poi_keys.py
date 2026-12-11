"""Write the POI tag keys osm2pgsql should keep."""

from __future__ import annotations

import argparse
from pathlib import Path

from registry_import.categories import poi_key_names
from registry_import.log import log


def write_keys(path: Path) -> list[str]:
    keys = poi_key_names()
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(keys) + "\n", encoding="utf-8")
    log("poi_keys", count=len(keys), path=str(path))
    return keys


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", required=True)
    args = parser.parse_args()
    write_keys(Path(args.out))


if __name__ == "__main__":
    main()
