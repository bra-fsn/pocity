"""Download the OSM extract, skipping it when the published md5 matches."""

from __future__ import annotations

import hashlib
import json
import os
import re
import subprocess
from pathlib import Path

from registry_import.db import upsert_meta
from registry_import.log import log
from registry_import.phases import phase

UA = "terrastead-registry/1"
MD5_RE = re.compile(r"^[0-9a-fA-F]{32}$")
WORK = Path(os.environ.get("REGISTRY_WORK", "/tmp/registry-work"))
CACHE = Path(os.environ.get("OSMCACHEDIR", "/cache"))


def parse_md5(text: str) -> str | None:
    """Geofabrik publishes `<hash>  <filename>`. Accept a bare hash too."""
    for line in text.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        token = stripped.split()[0]
        if MD5_RE.fullmatch(token):
            return token.lower()
        return None
    return None


def file_md5(path: Path) -> str:
    digest = hashlib.md5()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def should_download(local_md5: str | None, remote_md5: str | None) -> bool:
    if not remote_md5 or not local_md5:
        return True
    return local_md5.lower() != remote_md5.lower()


def extract_name() -> str:
    name = os.environ.get("OSM_EXTRACT_NAME", "").strip() or "extract"
    if "/" in name or "\\" in name or name in (".", ".."):
        raise SystemExit("OSM_EXTRACT_NAME must be a single path segment")
    return name


def url_basename(url: str) -> str:
    """Same name mapbuild/build.sh uses, so both share one cached file."""
    base = url.split("?", 1)[0].rstrip("/").rsplit("/", 1)[-1]
    if not base or base in (".", ".."):
        raise SystemExit("OSM_EXTRACT_URL has no file name")
    return base


def extract_path() -> Path:
    """/cache/osm/<basename of OSM_EXTRACT_URL>, shared with mapbuild."""
    url = os.environ.get("OSM_EXTRACT_URL", "").strip()
    return CACHE / "osm" / url_basename(url)


def _curl(url: str, dest: Path, *, silent_fail: bool, resume: bool = False) -> bool:
    dest.parent.mkdir(parents=True, exist_ok=True)
    cmd = [
        "curl",
        "-L",
        "--retry",
        "5",
        "--retry-delay",
        "2",
        "-A",
        UA,
        "-o",
        str(dest),
        url,
    ]
    if resume:
        cmd[1:1] = ["-C", "-"]
    if silent_fail:
        cmd.insert(1, "-fsS")
    else:
        cmd.insert(1, "-fL")
    result = subprocess.run(cmd, check=False)
    if result.returncode != 0:
        # A resumable partial is kept so the next run continues it.
        if dest.exists() and not resume:
            dest.unlink()
        if silent_fail:
            return False
        raise SystemExit(f"curl failed for {url} (exit {result.returncode})")
    return True


def osm_timestamp(path: Path) -> str:
    try:
        raw = subprocess.check_output(
            ["osmium", "fileinfo", "-e", "-j", str(path)],
            text=True,
        )
    except (subprocess.CalledProcessError, FileNotFoundError) as exc:
        log("osm_timestamp_unavailable", error=str(exc))
        return ""
    try:
        info = json.loads(raw)
    except json.JSONDecodeError:
        return ""
    header = info.get("header") or {}
    options = header.get("options") or {}
    if isinstance(options, dict):
        for key in ("osmosis_replication_timestamp", "timestamp"):
            value = options.get(key)
            if isinstance(value, str) and value:
                return value
    data = info.get("data") or {}
    stamps = data.get("timestamp") or {}
    if isinstance(stamps, dict):
        last = stamps.get("last")
        if isinstance(last, str):
            return last
    return ""


def download() -> Path:
    url = os.environ.get("OSM_EXTRACT_URL", "").strip()
    if not url:
        raise SystemExit("OSM_EXTRACT_URL is required")
    dest = extract_path()
    dest.parent.mkdir(parents=True, exist_ok=True)
    WORK.mkdir(parents=True, exist_ok=True)

    md5_file = WORK / "remote.md5"
    remote = ""
    if _curl(url + ".md5", md5_file, silent_fail=True):
        remote = parse_md5(md5_file.read_text(encoding="utf-8", errors="replace")) or ""
    local = file_md5(dest) if dest.is_file() else None
    if should_download(local, remote or None):
        partial = dest.with_name(dest.name + ".partial")
        log("download_start", url=url, dest=str(dest))
        _curl(url, partial, silent_fail=False, resume=True)
        partial.replace(dest)
        local = file_md5(dest)
        if remote and local != remote:
            raise SystemExit("downloaded extract md5 does not match the published md5")
        log("download_done", md5=local)
    else:
        log("download_skipped", md5=local, dest=str(dest))

    stamp = osm_timestamp(dest)
    (WORK / "extract.path").write_text(str(dest), encoding="utf-8")
    (WORK / "osm_timestamp.txt").write_text(stamp, encoding="utf-8")
    (WORK / "extract.md5").write_text(local or "", encoding="utf-8")
    upsert_meta(
        {
            "extract": extract_name(),
            "extract_url": url,
            "md5": local or "",
            "osm_timestamp": stamp,
        }
    )
    return dest


def main() -> None:
    with phase("download"):
        download()


if __name__ == "__main__":
    main()
