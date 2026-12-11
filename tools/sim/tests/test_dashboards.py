import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
DASH = ROOT / "deploy" / "local" / "grafana" / "dashboards"
ALLOWED = {"mimir", "loki", "pg"}


def _load(name: str) -> dict:
    return json.loads((DASH / name).read_text(encoding="utf-8"))


def _uids(node) -> set[str]:
    found: set[str] = set()
    if isinstance(node, dict):
        uid = node.get("uid")
        if isinstance(uid, str) and node.get("type") in {
            "prometheus",
            "loki",
            "grafana-postgresql-datasource",
            "postgres",
        }:
            found.add(uid)
        for value in node.values():
            found |= _uids(value)
    elif isinstance(node, list):
        for value in node:
            found |= _uids(value)
    return found


def test_dashboards_reference_provisioned_uids() -> None:
    files = {
        "economy.json": "terra-economy",
        "operations.json": "terra-operations",
        "city.json": "terra-city",
    }
    for name, uid in files.items():
        body = _load(name)
        assert body["uid"] == uid
        assert body["title"]
        uids = _uids(body)
        assert uids
        assert uids <= ALLOWED
        assert "victoria" not in json.dumps(body).lower()


def test_economy_panels_cover_the_spec() -> None:
    titles = " ".join(panel["title"].lower() for panel in _load("economy.json")["panels"])
    for needle in (
        "coin supply",
        "minted",
        "burned",
        "ratio",
        "median",
        "p90",
        "housing",
        "profit",
        "auction",
        "bankrupt",
        "tax",
    ):
        assert needle in titles


def test_operations_and_city() -> None:
    ops = " ".join(panel["title"].lower() for panel in _load("operations.json")["panels"])
    for needle in ("request", "latency", "tick", "fail", "connection", "config"):
        assert needle in ops
    city = _load("city.json")
    names = [item["name"] for item in city["templating"]["list"]]
    assert "city" in names
    blob = json.dumps(city)
    assert "game.city_hourly" in blob
    assert "terra_ro" not in blob or "pg" in blob
