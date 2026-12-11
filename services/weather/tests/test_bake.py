"""Hermetic tests for the weather bake. No live GFS download."""

from __future__ import annotations

import datetime as dt
import json
import math
import sys
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

import numpy as np
import pytest
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

import bake  # noqa: E402  (needs the sys.path entry above)

REPO = Path(__file__).resolve().parents[3]
CYCLE = dt.datetime(2026, 12, 10, 18, tzinfo=dt.UTC)
WANTED_ROWS = [
    ("TCDC", "entire atmosphere"),
    ("PRATE", "surface"),
    ("CRAIN", "surface"),
    ("CSNOW", "surface"),
    ("CFRZR", "surface"),
    ("CICEP", "surface"),
    ("TMP", "2 m above ground"),
    ("UGRD", "10 m above ground"),
    ("VGRD", "10 m above ground"),
    ("VIS", "surface"),
    ("CAPE", "surface"),
]


class Fixed:
    def __init__(self, cycle: dt.datetime = CYCLE) -> None:
        self.cycle = cycle

    def resolve(self, steps: int) -> dt.datetime:
        del steps
        return self.cycle

    def produce(self, cycle: dt.datetime, step: int) -> tuple[str, bytes, bytes]:
        return bake.valid_name(cycle, step), f"a{step}".encode(), f"b{step}".encode()


class SlowFixed(Fixed):
    def produce(self, cycle: dt.datetime, step: int) -> tuple[str, bytes, bytes]:
        if step == 0:
            import time

            time.sleep(0.05)
        return super().produce(cycle, step)


def test_parse_idx_matches_documented_line() -> None:
    line = "581:404542370:d=2026120918:TMP:2 m above ground:3 hour fcst:\n"
    assert bake.parse_idx(line) == [
        (404542370, "TMP", "2 m above ground", "3 hour fcst")
    ]


def test_plan_fetches_skips_averages_wrong_level_and_coalesces() -> None:
    rows: list[tuple[int, str, str, str]] = [
        (0, "TMP", "2 mb", "anl"),
        (10, "PRATE", "surface", "0-1 hour ave fcst"),
    ]
    offset = 20
    for name, level in WANTED_ROWS:
        rows.append((offset, name, level, "anl"))
        offset += 4
    groups = bake.plan_fetches(rows)
    assert len(groups) == 1
    keys = [item[2] for item in groups[0]]
    assert keys == [bake.WANTED[pair] for pair in WANTED_ROWS]
    assert groups[0][0][0] == 20
    assert groups[0][0][1] == 23  # next message starts at 24


def test_plan_fetches_reports_missing() -> None:
    with pytest.raises(RuntimeError, match="missing"):
        bake.plan_fetches([(0, "TMP", "2 m above ground", "anl")])


def test_fetch_step_uses_byte_ranges(monkeypatch: pytest.MonkeyPatch) -> None:
    blob = bytearray()
    rows: list[tuple[int, str, str, str]] = []

    def add(name: str, level: str, spec: str, payload: bytes) -> None:
        rows.append((len(blob), name, level, spec))
        blob.extend(payload)

    add("TMP", "2 mb", "anl", b"NO-2MB")
    add("PRATE", "surface", "0-1 hour ave fcst", b"AVE")
    for name, level in WANTED_ROWS:
        add(name, level, "anl", f"<{name}>".encode())
    idx = "".join(
        f"{i}:{off}:d=2026121018:{name}:{level}:{spec}:\n"
        for i, (off, name, level, spec) in enumerate(rows)
    ).encode()

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            self._send(write=True)

        def do_HEAD(self) -> None:
            self._send(write=False)

        def _send(self, write: bool) -> None:
            payload = idx if self.path.endswith(".idx") else bytes(blob)
            start, end = 0, len(payload) - 1
            status = 200
            header = self.headers.get("Range")
            if header and not self.path.endswith(".idx"):
                spec = header.split("=", 1)[1]
                left, right = spec.split("-", 1)
                start = int(left) if left else 0
                end = int(right) if right else len(payload) - 1
                status = 206
            chunk = payload[start : end + 1]
            self.send_response(status)
            self.send_header("Content-Length", str(len(chunk)))
            self.end_headers()
            if write:
                self.wfile.write(chunk)

        def log_message(self, fmt: str, *args: object) -> None:
            return

    server = HTTPServer(("127.0.0.1", 0), Handler)
    port = server.server_address[1]
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    monkeypatch.setattr(bake, "BASE", f"http://127.0.0.1:{port}")
    bake._reset_stats()
    try:
        messages = bake.fetch_step(CYCLE, 0)
        assert bake.stats["requests"] == 2  # idx + one coalesced range
        assert messages["tmp"] == b"<TMP>"
        assert messages["crain"] == b"<CRAIN>"
        assert b"NO-2MB" not in b"".join(messages.values())
        assert b"AVE" not in b"".join(messages.values())
        found = bake.find_cycle(1)
        assert found == bake.slot_cycle()
    finally:
        server.shutdown()
        server.server_close()


def test_pack_rain_and_snow_pixels() -> None:
    frame_a, frame_b = bake.pack(bake.synthetic_fields(0))
    # 19 E, 47.5 N sits in the rain band.
    rain_x, rain_y = 796, 170
    assert int(frame_b[rain_y, rain_x, 2]) == bake.TYPE_RAIN
    temp_c = 30.0 - 0.5 * 47.5
    expected_temp = int(np.clip(np.rint((temp_c + 50.0) / 100.0 * 255), 0, 255))
    assert int(frame_a[rain_y, rain_x, 2]) == expected_temp
    expected_cloud = int(np.clip(np.rint(0.90 * 255), 0, 255))
    assert int(frame_a[rain_y, rain_x, 0]) == expected_cloud
    precip = math.log1p(4.0 / bake.PRECIP_REF) / bake.LOG_MAX * 255
    assert int(frame_a[rain_y, rain_x, 1]) == int(np.clip(np.rint(precip), 0, 255))
    # 70 N is snow.
    assert int(frame_b[80, 0, 2]) == bake.TYPE_SNOW
    # Equator is dry, so the type channel is none even if a flag leaked.
    equator_y = round((90.0 - 0.0) / 0.25)
    assert int(frame_b[equator_y, 0, 2]) == bake.TYPE_NONE
    assert int(frame_a[equator_y, 0, 1]) == 0


def test_synthetic_png_is_full_grid() -> None:
    _valid, png_a, png_b = bake.SyntheticSource().produce(CYCLE, 0)
    for png in (png_a, png_b):
        assert png.startswith(b"\x89PNG")
        with Image.open(__import__("io").BytesIO(png)) as image:
            assert image.size == (1440, 721)
            assert image.mode == "RGBA"


def test_synthetic_resolve_does_not_fetch(monkeypatch: pytest.MonkeyPatch) -> None:
    def boom(*_args: object, **_kwargs: object) -> tuple[int, bytes]:
        raise AssertionError("network")

    monkeypatch.setattr(bake, "http", boom)
    cycle = bake.SyntheticSource().resolve(3)
    assert cycle is not None
    assert cycle.hour % 6 == 0
    assert cycle.tzinfo is not None


def test_dir_layout_skip_and_retention(tmp_path: Path) -> None:
    for name in ("2020-01-01T00Z", "2020-01-01T06Z", "2020-01-01T12Z"):
        folder = tmp_path / name / name
        folder.mkdir(parents=True)
        (folder / "a.png").write_bytes(b"old")
    (tmp_path / "keep-me").mkdir()
    (tmp_path / "1999-01-01T00Z.tmp").mkdir()
    out = bake.DirOutput(str(tmp_path))
    assert bake.run(out, SlowFixed(), 2) is True
    manifest = json.loads((tmp_path / "latest.json").read_text())
    assert manifest["cycle"] == "2026-12-10T18Z"
    assert manifest["steps"] == ["2026-12-10T18Z", "2026-12-10T19Z"]
    assert manifest["grid"]["w"] == 1440
    frame = tmp_path / "2026-12-10T18Z" / "2026-12-10T18Z" / "a.png"
    assert frame.read_bytes() == b"a0"
    assert (tmp_path / "2026-12-10T19Z").exists() is False
    assert (
        tmp_path / "2026-12-10T18Z" / "2026-12-10T19Z" / "b.png"
    ).read_bytes() == b"b1"
    uploads = out.uploads
    stamp = frame.stat().st_mtime_ns
    body = (tmp_path / "latest.json").read_bytes()
    assert bake.run(out, Fixed(), 2) is False
    assert out.uploads == uploads
    assert frame.stat().st_mtime_ns == stamp
    assert (tmp_path / "latest.json").read_bytes() == body
    assert not (tmp_path / "2020-01-01T00Z").exists()
    assert not (tmp_path / "2020-01-01T06Z").exists()
    assert (tmp_path / "2020-01-01T12Z").is_dir()
    assert (tmp_path / "2026-12-10T18Z").is_dir()
    assert (tmp_path / "keep-me").is_dir()
    assert not (tmp_path / "1999-01-01T00Z.tmp").exists()


def test_dir_upload_failure_keeps_manifest(tmp_path: Path) -> None:
    previous = {
        "cycle": "2020-01-01T00Z",
        "steps": ["2020-01-01T00Z"],
        "grid": bake.GRID,
        "generated": "x",
    }
    (tmp_path / "latest.json").write_text(json.dumps(previous))

    class Boom(bake.DirOutput):
        def put_frame(self, cycle: str, valid: str, name: str, png: bytes) -> None:
            if name == "b":
                raise RuntimeError("upload failed")
            super().put_frame(cycle, valid, name, png)

    out = Boom(str(tmp_path))
    with pytest.raises(RuntimeError, match="upload failed"):
        bake.run(out, Fixed(), 1)
    assert (
        json.loads((tmp_path / "latest.json").read_text())["cycle"] == "2020-01-01T00Z"
    )
    assert not (tmp_path / "2026-12-10T18Z").exists()


def test_s3_headers_retention_and_skip() -> None:
    boto3 = pytest.importorskip("boto3")
    moto = pytest.importorskip("moto")
    with moto.mock_aws():
        client = boto3.client("s3", region_name="eu-central-1")
        client.create_bucket(
            Bucket="terra-world",
            CreateBucketConfiguration={"LocationConstraint": "eu-central-1"},
        )
        for name in ("2020-01-01T00Z", "2020-01-01T06Z", "2020-01-01T12Z"):
            client.put_object(
                Bucket="terra-world", Key=f"wx/{name}/{name}/a.png", Body=b"old"
            )
        client.put_object(Bucket="terra-world", Key="wx/notes/readme.txt", Body=b"keep")

        class Recording:
            def __init__(self, inner: object) -> None:
                self.inner = inner
                self.puts: list[str] = []
                self.delimited = 0

            def put_object(self, **kwargs: object) -> object:
                self.puts.append(str(kwargs["Key"]))
                return self.inner.put_object(**kwargs)  # type: ignore[attr-defined]

            def list_objects_v2(self, **kwargs: object) -> object:
                if kwargs.get("Delimiter") == "/" and kwargs.get("Prefix") == "wx/":
                    self.delimited += 1
                return self.inner.list_objects_v2(**kwargs)  # type: ignore[attr-defined]

            def __getattr__(self, name: str) -> object:
                return getattr(self.inner, name)

        recorder = Recording(client)
        out = bake.S3Output(recorder, "terra-world")
        assert bake.run(out, Fixed(), 2) is True
        assert recorder.delimited >= 1
        head = client.head_object(Bucket="terra-world", Key="wx/latest.json")
        assert head["CacheControl"] == "max-age=300"
        assert head["ContentType"] == "application/json"
        frame_key = "wx/2026-12-10T18Z/2026-12-10T18Z/a.png"
        frame = client.head_object(Bucket="terra-world", Key=frame_key)
        assert frame["CacheControl"] == "public, max-age=31536000, immutable"
        assert frame["ContentType"] == "image/png"
        assert (
            client.get_object(Bucket="terra-world", Key=frame_key)["Body"].read()
            == b"a0"
        )
        manifest = json.loads(
            client.get_object(Bucket="terra-world", Key="wx/latest.json")["Body"].read()
        )
        assert manifest["steps"] == ["2026-12-10T18Z", "2026-12-10T19Z"]
        listed = _cycle_prefixes(client)
        assert listed == ["2020-01-01T12Z", "2026-12-10T18Z"]
        assert (
            client.get_object(Bucket="terra-world", Key="wx/notes/readme.txt")[
                "Body"
            ].read()
            == b"keep"
        )
        puts = list(recorder.puts)
        etag = frame["ETag"]
        assert bake.run(out, Fixed(), 2) is False
        assert recorder.puts == puts
        again = client.head_object(Bucket="terra-world", Key=frame_key)
        assert again["ETag"] == etag


def test_s3_failed_upload_does_not_replace_manifest() -> None:
    boto3 = pytest.importorskip("boto3")
    moto = pytest.importorskip("moto")
    with moto.mock_aws():
        client = boto3.client("s3", region_name="eu-central-1")
        client.create_bucket(
            Bucket="terra-world",
            CreateBucketConfiguration={"LocationConstraint": "eu-central-1"},
        )
        previous = json.dumps(
            {"cycle": "2020-01-01T00Z", "steps": ["2020-01-01T00Z"]}
        ).encode()
        client.put_object(
            Bucket="terra-world",
            Key="wx/latest.json",
            Body=previous,
            ContentType="application/json",
            CacheControl="max-age=300",
        )

        class Boom(bake.S3Output):
            def put_frame(self, cycle: str, valid: str, name: str, png: bytes) -> None:
                if name == "b":
                    raise RuntimeError("upload failed")
                super().put_frame(cycle, valid, name, png)

        out = Boom(client, "terra-world")
        with pytest.raises(RuntimeError, match="upload failed"):
            bake.run(out, Fixed(), 1)
        body = client.get_object(Bucket="terra-world", Key="wx/latest.json")[
            "Body"
        ].read()
        assert body == previous
        assert (
            client.get_object(
                Bucket="terra-world", Key="wx/2026-12-10T18Z/2026-12-10T18Z/a.png"
            )["Body"].read()
            == b"a0"
        )


def test_s3_from_env_requires_endpoint(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("S3_ENDPOINT", raising=False)
    with pytest.raises(RuntimeError, match="S3_ENDPOINT"):
        bake.S3Output.from_env()


def test_cli_fixture_once(tmp_path: Path) -> None:
    code = bake.main(
        [
            "--once",
            "--steps",
            "1",
            "--fixture",
            "synthetic",
            "--output",
            "dir",
            "--out",
            str(tmp_path),
        ]
    )
    assert code == 0
    manifest = json.loads((tmp_path / "latest.json").read_text())
    assert manifest["grid"]["h"] == 721
    assert len(manifest["steps"]) == 1
    png = next((tmp_path / manifest["cycle"]).glob("*/a.png"))
    assert png.stat().st_size > 1000
    again = bake.main(
        [
            "--once",
            "--steps",
            "1",
            "--fixture",
            "synthetic",
            "--output",
            "dir",
            "--out",
            str(tmp_path),
        ]
    )
    assert again == 0


def test_cli_rejects_zero_steps(tmp_path: Path) -> None:
    assert (
        bake.main(["--once", "--steps", "0", "--output", "dir", "--out", str(tmp_path)])
        == 1
    )


def test_parse_requested_by() -> None:
    assert (
        bake.parse_requested_by(b'{"ts":"2026-12-10T00:00:00Z","requested_by":"ada"}')
        == "ada"
    )
    assert bake.parse_requested_by(b"not-json") is None
    assert bake.parse_requested_by(b"{}") is None


def test_client_base_is_world_wx() -> None:
    text = (REPO / "web/js/weather/weather.js").read_text()
    assert 'base = "/world/wx"' in text
    assert 'base = "/wx"' not in text
    assert 'get("wx")' in text


def _cycle_prefixes(client: object) -> list[str]:
    resp = client.list_objects_v2(Bucket="terra-world", Prefix="wx/", Delimiter="/")  # type: ignore[attr-defined]
    names = []
    for item in resp.get("CommonPrefixes", []):
        name = str(item["Prefix"])[len("wx/") :].strip("/")
        if bake.CYCLE_RE.fullmatch(name):
            names.append(name)
    return sorted(names)
