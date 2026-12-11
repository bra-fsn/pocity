"""python -m reality {economy|hazards|loop}."""

from __future__ import annotations

import argparse
import asyncio
import sys

from reality.economy.run import run_economy
from reality.hazards.run import run_hazards
from reality.log import error
from reality.schedule import serve
from reality.settings import load_settings


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="reality")
    sub = parser.add_subparsers(dest="command", required=True)
    economy = sub.add_parser("economy", help="fetch reality snapshots")
    economy.add_argument("--once", action="store_true", help="run one fetch and exit")
    hazards = sub.add_parser("hazards", help="fetch hazard events")
    hazards.add_argument("--once", action="store_true", help="run one poll and exit")
    sub.add_parser("loop", help="hazards every 10 minutes, economy daily at 03:00 UTC")
    args = parser.parse_args(argv)
    try:
        settings = load_settings()
    except ValueError as exc:
        error("config", error=str(exc))
        return 2
    try:
        if args.command == "economy":
            if args.once:
                return run_economy(settings)
            return asyncio.run(serve(settings, economy=True, hazards=False))
        if args.command == "hazards":
            if args.once:
                return run_hazards(settings)
            return asyncio.run(serve(settings, economy=False, hazards=True))
        return asyncio.run(serve(settings, economy=True, hazards=True))
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    sys.exit(main())
