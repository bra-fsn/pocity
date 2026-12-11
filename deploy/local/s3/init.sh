#!/bin/bash
# Idempotent buckets. terra-world is world-readable so the edge can proxy it
# without signing. terra-private and terra-obs are not.
set -euo pipefail

: "${S3_ENDPOINT:?}"
: "${S3_BUCKET_WORLD:?}"
: "${S3_BUCKET_PRIVATE:?}"

export AWS_EC2_METADATA_DISABLED=true
export AWS_REQUEST_CHECKSUM_CALCULATION=when_required
export AWS_RESPONSE_CHECKSUM_VALIDATION=when_required
export AWS_PAGER=""

config_dir="$(mktemp -d)"
cat > "${config_dir}/config" <<'EOF'
[default]
s3 =
    addressing_style = path
EOF
export AWS_CONFIG_FILE="${config_dir}/config"

create_bucket() {
    bucket="$1"
    if aws --endpoint-url "$S3_ENDPOINT" s3api head-bucket --bucket "$bucket" >/dev/null 2>&1; then
        echo "bucket ${bucket} exists"
    else
        aws --endpoint-url "$S3_ENDPOINT" s3 mb "s3://${bucket}"
        echo "created bucket ${bucket}"
    fi
}

create_bucket "$S3_BUCKET_WORLD"
create_bucket "$S3_BUCKET_PRIVATE"
create_bucket "${OBS_BUCKET:-terra-obs}"

policy="$(cat <<EOF
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Sid": "PublicRead",
      "Effect": "Allow",
      "Principal": "*",
      "Action": "s3:GetObject",
      "Resource": "arn:aws:s3:::${S3_BUCKET_WORLD}/*"
    }
  ]
}
EOF
)"

if aws --endpoint-url "$S3_ENDPOINT" s3api put-bucket-policy \
    --bucket "$S3_BUCKET_WORLD" --policy "$policy"; then
    echo "public read policy on ${S3_BUCKET_WORLD}"
else
    echo "warning: public bucket policy was not applied"
fi
