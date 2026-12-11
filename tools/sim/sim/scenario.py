"""Scenario YAML. Shares use the largest-remainder method so counts sum to N."""

from __future__ import annotations

import math
from dataclasses import dataclass, field
from pathlib import Path

import yaml

from sim.vocab import HOBBIES

ROOT = Path(__file__).resolve().parents[1]
SCENARIOS = ROOT / "scenarios"

ARCHETYPES: tuple[str, ...] = (
    "drifter",
    "renter",
    "landlord",
    "shopkeeper",
    "flipper",
    "politician",
    "absent",
)


@dataclass
class ArchetypeSpec:
    name: str
    share: float
    professions: list[str]
    hobbies: list[str]


@dataclass
class Bounds:
    max_supply_drift_per_day: float = 0.03
    max_npc_share_drop_per_day: float = 0.05


@dataclass
class RateLimits:
    mutate_per_s: float = 2.0
    mutate_burst: float = 10.0
    read_per_s: float = 30.0


@dataclass
class Scenario:
    name: str
    city_id: int
    city_name: str
    country: str
    tz: str
    center_lon: float
    center_lat: float
    bots: int
    days: int
    tick_acceleration: float
    seed: int
    locale: str
    bounds: Bounds
    rates: RateLimits
    archetypes: dict[str, ArchetypeSpec] = field(default_factory=dict)
    grace_days: int = 30
    fire_sale_days: int = 90
    reset_after_days: int = 90
    starter_grant_centi: int = 120_000
    path: Path | None = None

    def counts(self) -> dict[str, int]:
        shares = {name: spec.share for name, spec in self.archetypes.items()}
        return allocate(shares, self.bots)


def allocate(shares: dict[str, float], n: int) -> dict[str, int]:
    """Largest remainder. Ties break by archetype name so the split is stable."""
    if n < 0:
        raise ValueError("bot count is negative")
    total = sum(shares.values())
    if shares and abs(total - 1.0) > 1e-6:
        raise ValueError(f"archetype shares sum to {total}, not 1")
    raw = {name: share * n for name, share in shares.items()}
    floors = {name: int(math.floor(value + 1e-9)) for name, value in raw.items()}
    left = n - sum(floors.values())
    ranked = sorted(shares, key=lambda name: (raw[name] - floors[name], name), reverse=True)
    for name in ranked:
        if left <= 0:
            break
        floors[name] += 1
        left -= 1
    return floors


def load_scenario(name_or_path: str) -> Scenario:
    path = Path(name_or_path)
    if not path.is_file():
        candidate = SCENARIOS / f"{name_or_path}.yaml"
        if not candidate.is_file():
            raise FileNotFoundError(name_or_path)
        path = candidate
    raw = yaml.safe_load(path.read_text(encoding="utf-8"))
    if not isinstance(raw, dict):
        raise ValueError(f"{path} is not a mapping")
    # The scenario file states its own place; there is no hidden default city.
    for required in ("city_name", "country", "tz", "center"):
        if required not in raw:
            raise ValueError(f"{path}: scenario must set {required}")
    center = raw["center"]
    bounds_raw = raw.get("sim_bounds") or {}
    rates_raw = raw.get("rate_limits") or {}
    archetypes: dict[str, ArchetypeSpec] = {}
    block = raw.get("archetypes") or {}
    for name in ARCHETYPES:
        spec = block.get(name) or {}
        hobbies = list(spec.get("hobbies") or HOBBIES[:2])
        professions = list(spec.get("professions") or ["clerk"])
        archetypes[name] = ArchetypeSpec(
            name=name,
            share=float(spec.get("share", 0)),
            professions=professions,
            hobbies=hobbies,
        )
    scenario = Scenario(
        name=str(raw.get("name") or path.stem),
        city_id=int(raw["city_id"]),
        city_name=str(raw["city_name"]),
        country=str(raw["country"]),
        tz=str(raw["tz"]),
        center_lon=float(center[0]),
        center_lat=float(center[1]),
        bots=int(raw["bots"]),
        days=int(raw["days"]),
        tick_acceleration=float(raw["tick_acceleration"]),
        seed=int(raw.get("seed", 1)),
        locale=str(raw.get("locale") or "en"),
        bounds=Bounds(
            max_supply_drift_per_day=float(bounds_raw.get("max_supply_drift_per_day", 0.03)),
            max_npc_share_drop_per_day=float(bounds_raw.get("max_npc_share_drop_per_day", 0.05)),
        ),
        rates=RateLimits(
            mutate_per_s=float(rates_raw.get("mutate_per_s", 2)),
            mutate_burst=float(rates_raw.get("mutate_burst", 10)),
            read_per_s=float(rates_raw.get("read_per_s", 30)),
        ),
        archetypes=archetypes,
        grace_days=int(raw.get("grace_days", 30)),
        fire_sale_days=int(raw.get("fire_sale_days", 90)),
        reset_after_days=int(raw.get("reset_after_days", 90)),
        starter_grant_centi=int(raw.get("starter_grant_centi", 120_000)),
        path=path,
    )
    scenario.counts()
    return scenario
