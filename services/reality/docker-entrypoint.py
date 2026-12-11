"""Compose sets command to `loop`. Acceptance invokes `python -m reality ...`."""

from __future__ import annotations

import os
import sys


def main() -> None:
    args = sys.argv[1:]
    if not args:
        args = ["loop"]
    if args[0] in {"python", "python3", "python3.12"}:
        os.execvp(args[0], args)
    os.execvp(sys.executable, [sys.executable, "-m", "reality", *args])


if __name__ == "__main__":
    main()
