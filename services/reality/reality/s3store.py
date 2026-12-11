"""Archive raw downloads under terra-private/reality/raw/<source>/<date>/."""

from __future__ import annotations

from datetime import UTC, datetime

import boto3
from botocore.config import Config
from botocore.exceptions import ClientError

from reality.settings import Settings


class RawStore:
    def __init__(self, settings: Settings) -> None:
        addressing = "path" if settings.s3_path_style else "auto"
        self._bucket = settings.bucket_private
        self._client = boto3.client(
            "s3",
            endpoint_url=settings.s3_endpoint,
            region_name=settings.s3_region,
            aws_access_key_id=settings.s3_access_key_id,
            aws_secret_access_key=settings.s3_secret_access_key,
            config=Config(
                s3={"addressing_style": addressing},
                signature_version="s3v4",
                retries={"max_attempts": 3, "mode": "standard"},
            ),
        )

    def put(self, source: str, name: str, body: bytes, content_type: str) -> str:
        day = datetime.now(UTC).date().isoformat()
        key = f"reality/raw/{source}/{day}/{name}"
        self._client.put_object(
            Bucket=self._bucket,
            Key=key,
            Body=body,
            ContentType=content_type,
        )
        return key

    def exists(self, key: str) -> bool:
        try:
            self._client.head_object(Bucket=self._bucket, Key=key)
        except ClientError as exc:
            code = str(exc.response.get("Error", {}).get("Code", ""))
            if code in {"404", "NoSuchKey", "NotFound"}:
                return False
            raise
        return True

    def today_key(self, source: str, name: str) -> str:
        day = datetime.now(UTC).date().isoformat()
        return f"reality/raw/{source}/{day}/{name}"


def content_type_for(name: str) -> str:
    if name.endswith(".json"):
        return "application/json"
    if name.endswith(".csv"):
        return "text/csv"
    if name.endswith(".tsv"):
        return "text/tab-separated-values"
    if name.endswith(".gz"):
        return "application/gzip"
    return "application/octet-stream"


def archive(store: RawStore, source: str, name: str, body: bytes) -> str:
    return store.put(source, name, body, content_type_for(name))
