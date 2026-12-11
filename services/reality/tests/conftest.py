from pathlib import Path

FIXTURES = Path(__file__).resolve().parent / "fixtures"


def read_bytes(name: str) -> bytes:
    return (FIXTURES / name).read_bytes()
