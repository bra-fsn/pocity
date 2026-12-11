"""Upload basemap.pmtiles, then tiles/manifest.json.

Multipart is used for every archive, including small ones: S3 allows a
single trailing part under 5 MiB, and a planet archive stays under the
10_000-part cap at 64 MiB parts. The manifest is written last.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

import boto3
from botocore.client import BaseClient
from botocore.config import Config
from botocore.exceptions import BotoCoreError, ClientError
from pmtiles_meta import (
    PART_BYTES,
    PmtilesError,
    part_sizes,
    read_header_file,
    should_skip,
    sidecar_matches,
)

# The archive key is content-addressed: tiles/basemap-<sha256[:16]>.pmtiles.
# It is never overwritten, so the edge may cache ranges of it forever. The
# manifest (basemap.key) tells clients which key is current.
BASEMAP_PREFIX = "tiles/basemap-"
MANIFEST_KEY = "tiles/manifest.json"
BASEMAP_CACHE = "public, max-age=31536000, immutable"
MANIFEST_CACHE = "max-age=300"
BASEMAP_TYPE = "application/vnd.pmtiles"
SIDECAR_NAME = "basemap.build.json"
MISSING = {"404", "NoSuchKey", "NotFound", "NoSuchBucket"}


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description="Publish the basemap to object storage")
    parser.add_argument("--extract-md5", required=True)
    parser.add_argument("--pmtiles", type=Path, default=Path("/out/basemap.pmtiles"))
    parser.add_argument("--action-file", type=Path)
    commands = parser.add_subparsers(dest="cmd", required=True)
    commands.add_parser("decide")
    commands.add_parser("put")
    args = parser.parse_args(argv)
    if args.cmd == "decide":
        action = decide(args.pmtiles, args.extract_md5)
        if args.action_file is None:
            raise PmtilesError("decide requires --action-file")
        args.action_file.write_text(action + "\n", encoding="utf-8")
        log("info", "basemap decision", action=action)
        return
    put(args.pmtiles, args.extract_md5)


def decide(pmtiles: Path, extract_md5: str) -> str:
    version = planetiler_version()
    client = s3_client()
    bucket = bucket_name()
    manifest = get_json(client, bucket, MANIFEST_KEY)
    current = manifest.get("basemap", {}).get("key") if manifest else None
    exists = isinstance(current, str) and object_exists(client, bucket, current)
    if should_skip(manifest, extract_md5, version, exists):
        return "skip"
    if pmtiles.is_file() and archive_matches_contract(pmtiles):
        sidecar = read_json(pmtiles.with_name(SIDECAR_NAME))
        if sidecar_matches(sidecar, extract_md5, version, pmtiles.stat().st_size):
            return "upload"
    return "build"


def put(pmtiles: Path, extract_md5: str) -> None:
    if not archive_matches_contract(pmtiles):
        raise PmtilesError("archive is missing or its zoom range is not 0-14")
    version = planetiler_version()
    size = pmtiles.stat().st_size
    sidecar = {
        "extract_md5": extract_md5,
        "planetiler": version,
        "bytes": size,
    }
    sidecar_path = pmtiles.with_name(SIDECAR_NAME)
    write_json(sidecar_path, sidecar)
    client = s3_client()
    bucket = bucket_name()
    digest = file_sha256(pmtiles)
    key = basemap_key(digest)
    if object_exists(client, bucket, key):
        log("info", "basemap key already present; not uploading again", key=key)
    else:
        uploaded = upload_multipart(client, bucket, key, pmtiles, size)
        if uploaded != digest:
            raise PmtilesError("archive changed while it was being uploaded")
    header = read_header_file(pmtiles)
    manifest = {
        "extract": extract_name(),
        "built_at": datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "bbox": header["bbox"],
        "basemap": {
            "minzoom": header["minzoom"],
            "maxzoom": header["maxzoom"],
            "bytes": size,
            "sha256": digest,
            "key": key,
        },
        "terrain": {
            "encoding": "terrarium",
            "minzoom": 0,
            "maxzoom": 14,
            "tiles": "/world/terrain/{z}/{x}/{y}.png",
            "sources": ["SRTM", "GMTED2010", "ETOPO1"],
        },
        "extract_url": extract_url(),
        "extract_md5": extract_md5,
        "planetiler": version,
    }
    body = (json.dumps(manifest, indent=2) + "\n").encode("utf-8")
    client.put_object(
        Bucket=bucket,
        Key=MANIFEST_KEY,
        Body=body,
        ContentType="application/json",
        CacheControl=MANIFEST_CACHE,
    )
    log(
        "info",
        "wrote manifest",
        key=MANIFEST_KEY,
        basemap=key,
        extract=manifest["extract"],
        bbox=manifest["bbox"],
        bytes=size,
        sha256=digest,
    )


def basemap_key(digest: str) -> str:
    return f"{BASEMAP_PREFIX}{digest[:16]}.pmtiles"


def file_sha256(path: Path) -> str:
    hasher = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 22), b""):
            hasher.update(chunk)
    return hasher.hexdigest()


def upload_multipart(
    client: BaseClient,
    bucket: str,
    key: str,
    path: Path,
    total: int,
) -> str:
    sizes = part_sizes(total, PART_BYTES)
    created = client.create_multipart_upload(
        Bucket=bucket,
        Key=key,
        ContentType=BASEMAP_TYPE,
        CacheControl=BASEMAP_CACHE,
    )
    upload_id = created["UploadId"]
    hasher = hashlib.sha256()
    parts: list[dict[str, Any]] = []
    log("info", "started multipart upload", key=key, bytes=total, parts=len(sizes))
    try:
        with path.open("rb") as handle:
            for number, size in enumerate(sizes, start=1):
                chunk = handle.read(size)
                if len(chunk) != size:
                    raise PmtilesError("archive ended before the planned part")
                hasher.update(chunk)
                response = client.upload_part(
                    Bucket=bucket,
                    Key=key,
                    UploadId=upload_id,
                    PartNumber=number,
                    Body=chunk,
                )
                parts.append({"ETag": response["ETag"], "PartNumber": number})
                log("info", "uploaded part", part=number, parts=len(sizes), bytes=size)
        client.complete_multipart_upload(
            Bucket=bucket,
            Key=key,
            UploadId=upload_id,
            MultipartUpload={"Parts": parts},
        )
    except Exception:
        abort_multipart(client, bucket, key, upload_id)
        raise
    log("info", "completed multipart upload", key=key, parts=len(parts))
    return hasher.hexdigest()


def abort_multipart(client: BaseClient, bucket: str, key: str, upload_id: str) -> None:
    try:
        client.abort_multipart_upload(Bucket=bucket, Key=key, UploadId=upload_id)
    except (ClientError, BotoCoreError) as exc:
        log("error", "abort multipart upload failed", error=str(exc))


def archive_matches_contract(path: Path) -> bool:
    if not path.is_file():
        return False
    try:
        header = read_header_file(path)
    except (OSError, PmtilesError):
        return False
    return header["minzoom"] == 0 and header["maxzoom"] == 14


def s3_client() -> BaseClient:
    os.environ.setdefault("AWS_EC2_METADATA_DISABLED", "true")
    os.environ.setdefault("AWS_REQUEST_CHECKSUM_CALCULATION", "when_required")
    os.environ.setdefault("AWS_RESPONSE_CHECKSUM_VALIDATION", "when_required")
    force = os.environ.get("S3_FORCE_PATH_STYLE", "true").lower() in {"1", "true", "yes"}
    return boto3.client(
        "s3",
        endpoint_url=required("S3_ENDPOINT"),
        region_name=os.environ.get("S3_REGION", "eu-central-1"),
        aws_access_key_id=required("S3_ACCESS_KEY_ID"),
        aws_secret_access_key=required("S3_SECRET_ACCESS_KEY"),
        config=Config(
            s3={"addressing_style": "path" if force else "virtual"},
            request_checksum_calculation="when_required",
            response_checksum_validation="when_required",
            connect_timeout=10,
            read_timeout=600,
            retries={"max_attempts": 5, "mode": "standard"},
        ),
    )


def get_json(client: BaseClient, bucket: str, key: str) -> dict[str, Any] | None:
    try:
        obj = client.get_object(Bucket=bucket, Key=key)
    except ClientError as exc:
        if error_code(exc) in MISSING:
            return None
        raise
    payload = json.loads(obj["Body"].read().decode("utf-8"))
    if not isinstance(payload, dict):
        raise PmtilesError(f"{key} is not a JSON object")
    return payload


def object_exists(client: BaseClient, bucket: str, key: str) -> bool:
    try:
        client.head_object(Bucket=bucket, Key=key)
    except ClientError as exc:
        if error_code(exc) in MISSING:
            return False
        raise
    return True


def read_json(path: Path) -> dict[str, Any] | None:
    if not path.is_file():
        return None
    payload = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(payload, dict):
        raise PmtilesError(f"{path.name} is not a JSON object")
    return payload


def write_json(path: Path, payload: dict[str, Any]) -> None:
    temporary = path.with_suffix(path.suffix + ".tmp")
    temporary.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    temporary.replace(path)


def error_code(exc: ClientError) -> str:
    code = exc.response.get("Error", {}).get("Code", "")
    return str(code)


def bucket_name() -> str:
    return required("S3_BUCKET_WORLD")


def extract_name() -> str:
    name = required("OSM_EXTRACT_NAME").strip()
    if not name or any(char in name for char in "\r\n"):
        raise PmtilesError("OSM_EXTRACT_NAME is empty")
    return name


def extract_url() -> str:
    return required("OSM_EXTRACT_URL")


def planetiler_version() -> str:
    return required("PLANETILER_VERSION")


def required(name: str) -> str:
    value = os.environ.get(name, "").strip()
    if not value:
        raise PmtilesError(f"{name} is not set")
    return value


def log(level: str, msg: str, **fields: object) -> None:
    record: dict[str, object] = {
        "ts": datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "level": level,
        "msg": msg,
    }
    record.update(fields)
    print(json.dumps(record, default=str), flush=True)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, ClientError, BotoCoreError) as exc:
        log("error", str(exc) or exc.__class__.__name__)
        sys.exit(1)
