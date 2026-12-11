"""Environment configuration. Secrets stay in the environment."""

from __future__ import annotations

import os
from dataclasses import dataclass

# Contract hazards.yaml radius_km, except earthquake which comes from the env.
DEFAULT_RADIUS_KM: dict[str, float] = {
    "earthquake": 60.0,
    "flood": 15.0,
    "fire": 8.0,
    "storm": 40.0,
    "volcano": 20.0,
    "drought": 0.0,
}

HAZARD_INTERVAL_S = 600
ECONOMY_HOUR_UTC = 3


def _flag(name: str, default: bool = False) -> bool:
    raw = os.environ.get(name)
    if raw is None:
        return default
    return raw.strip().lower() in {"1", "true", "yes", "on"}


def _countries() -> list[str] | None:
    raw = os.environ.get("REALITY_COUNTRIES", "").strip()
    if not raw:
        return None
    return [part.strip().upper() for part in raw.split(",") if part.strip()]


def _bbox() -> tuple[float, float, float, float] | None:
    raw = os.environ.get("REGISTRY_BBOX", "").strip()
    if not raw:
        return None
    parts = [piece.strip() for piece in raw.split(",")]
    if len(parts) != 4:
        raise ValueError("REGISTRY_BBOX must be w,s,e,n")
    west, south, east, north = (float(part) for part in parts)
    return (west, south, east, north)


def _quake_radius() -> float:
    raw = os.environ.get("HAZARD_RADIUS_EARTHQUAKE_KM", "").strip()
    if not raw:
        return DEFAULT_RADIUS_KM["earthquake"]
    return float(raw)


@dataclass(frozen=True)
class Settings:
    database_url: str
    nats_url: str
    s3_endpoint: str
    s3_region: str
    s3_access_key_id: str
    s3_secret_access_key: str
    s3_path_style: bool
    bucket_private: str
    countries: list[str] | None
    quake_radius_km: float
    firms_map_key: str
    registry_bbox: tuple[float, float, float, float] | None

    def radius_km(self, kind: str) -> float:
        if kind == "earthquake":
            return self.quake_radius_km
        return DEFAULT_RADIUS_KM.get(kind, 0.0)


def load_settings() -> Settings:
    def need(name: str) -> str:
        value = os.environ.get(name, "").strip()
        if not value:
            raise ValueError(f"missing {name}")
        return value

    firms = os.environ.get("FIRMS_MAP_KEY", "").strip()
    return Settings(
        database_url=need("DATABASE_URL"),
        nats_url=os.environ.get("NATS_URL", "nats://127.0.0.1:4222").strip(),
        s3_endpoint=need("S3_ENDPOINT"),
        s3_region=os.environ.get("S3_REGION", "eu-central-1").strip(),
        s3_access_key_id=need("S3_ACCESS_KEY_ID"),
        s3_secret_access_key=need("S3_SECRET_ACCESS_KEY"),
        s3_path_style=_flag("S3_FORCE_PATH_STYLE", default=True),
        bucket_private=os.environ.get("S3_BUCKET_PRIVATE", "terra-private").strip(),
        countries=_countries(),
        quake_radius_km=_quake_radius(),
        firms_map_key=firms,
        registry_bbox=_bbox(),
    )
