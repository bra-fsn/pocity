import json
from pathlib import Path

from sim.runner import main

CHARTS = {
    "supply_per_player.png",
    "gini.png",
    "housing_mobility.png",
    "business_survival.png",
    "npc_share.png",
    "time_to_first_home.png",
    "bankruptcy_funnel.png",
}


def _run(out: Path, scenario: str, days: int | None = None) -> int:
    argv = ["--scenario", scenario, "--fixture", "--out", str(out)]
    if days is not None:
        argv.extend(["--days", str(days)])
    return main(argv)


def _statuses(out: Path) -> list[tuple[str, str]]:
    checks = json.loads((out / "checks.json").read_text(encoding="utf-8"))
    return [(item["id"], item["status"]) for item in checks]


def test_fixture_report_and_repro(tmp_path: Path) -> None:
    first = tmp_path / "a"
    second = tmp_path / "b"
    assert _run(first, "budapest-fixture") == 0
    assert _run(second, "budapest-fixture") == 0
    assert _statuses(first) == _statuses(second)
    report = (first / "report.md").read_text(encoding="utf-8")
    assert "Health checks" in report
    assert "Tuning suggestions" in report
    for name in CHARTS:
        data = (first / "charts" / name).read_bytes()
        assert data.startswith(b"\x89PNG")
        assert "data:image/png;base64," in report
    events = (first / "events.jsonl").read_text(encoding="utf-8")
    assert '"action": "onboard"' in events
    assert '"action": "open_business"' in events
    onboarded = [
        json.loads(line)
        for line in events.splitlines()
        if json.loads(line).get("action") == "onboard"
    ]
    assert any(
        item["archetype"] == "renter" and item["detail"].get("housing") == "renter"
        for item in onboarded
    )
    for line in events.splitlines():
        item = json.loads(line)
        if item["archetype"] == "drifter":
            assert item["action"] not in {"buy", "bid", "open_business", "list_sale", "list_rental"}
        if item["archetype"] == "absent":
            game_day = item["game_time"][:10]
            assert game_day <= "2026-03-04"
    again = tmp_path / "rebuilt"
    again.mkdir()
    for name in ("run.json", "snapshots.csv", "events.jsonl"):
        (again / name).write_bytes((first / name).read_bytes())
    assert main(["--report-only", "--out", str(again)]) == 0
    assert _statuses(again) == _statuses(first)


def test_refuses_acceleration_mismatch(monkeypatch, tmp_path: Path) -> None:
    from sim.api import Health

    async def fake_health(self):
        return Health(
            status="ok", config_version=1, acceleration=1, epoch_raw="2026-01-01T00:00:00Z"
        )

    monkeypatch.setattr("sim.api.TerraClient.health", fake_health)
    code = main(
        [
            "--scenario",
            "budapest-fixture",
            "--days",
            "1",
            "--out",
            str(tmp_path / "mismatch"),
            "--api-base",
            "http://127.0.0.1:9/api/v1",
        ]
    )
    assert code == 2
