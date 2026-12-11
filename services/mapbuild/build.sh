#!/usr/bin/bash
# Build OpenMapTiles basemap.pmtiles and publish it to the world bucket.
# The OSM PBF is cached at /cache/osm/<basename of OSM_EXTRACT_URL>; the
# registry import uses the same path on the shared osmcache volume, so the
# extract is downloaded once. Planetiler's Natural
# Earth and water sources land in /cache/planetiler. When /out is not already
# a mount, it is a symlink onto that volume so a planet-sized archive fits.
set -euo pipefail

log() {
    local level="$1"
    shift
    MAPBUILD_LOG_LEVEL="${level}" MAPBUILD_LOG_MSG="$*" python3 -c '
import datetime, json, os, sys
print(json.dumps({
    "ts": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "level": os.environ["MAPBUILD_LOG_LEVEL"],
    "msg": os.environ["MAPBUILD_LOG_MSG"],
}), flush=True, file=sys.stderr)
'
}

require() {
    local name="$1"
    if [[ -z "${!name:-}" ]]; then
        log error "${name} is not set"
        exit 1
    fi
}

if [[ "${1:-}" == "--once" ]]; then
    shift
fi
if [[ "$#" -gt 0 ]]; then
    log error "unknown arguments: $*"
    exit 2
fi

require OSM_EXTRACT_URL
require OSM_EXTRACT_NAME
require S3_ENDPOINT
require S3_ACCESS_KEY_ID
require S3_SECRET_ACCESS_KEY
require S3_BUCKET_WORLD
require PLANETILER_VERSION

UA="terrastead-mapbuild/${PLANETILER_VERSION} (local basemap build)"
# The seven launch locales (config/locales.json is the source of truth).
LANGUAGES="${MAPBUILD_LANGUAGES:-en,hu,de,es,fr,pt,ja}"

url_basename() {
    local url="${1%%\?*}"
    url="${url%/}"
    local base="${url##*/}"
    if [[ -z "${base}" || "${base}" == "." || "${base}" == ".." ]]; then
        log error "OSM_EXTRACT_URL has no file name"
        exit 1
    fi
    printf '%s\n' "${base}"
}

fetch_md5() {
    local url="$1"
    local tmp
    tmp="$(mktemp)"
    if curl -fsSL --retry 5 --retry-delay 2 --retry-all-errors \
        -A "${UA}" -o "${tmp}" "${url}.md5"; then
        local token
        token="$(awk 'NF { print $1; exit }' "${tmp}" | tr -d '\r')"
        rm -f "${tmp}"
        token="${token,,}"
        if [[ "${token}" =~ ^[0-9a-f]{32}$ ]]; then
            printf '%s\n' "${token}"
            return 0
        fi
        log info "remote checksum was not an md5; hashing the file instead"
        return 1
    fi
    rm -f "${tmp}"
    log info "no remote md5; hashing the downloaded file"
    return 1
}

file_md5() {
    md5sum "$1" | awk '{ print $1 }'
}

download_extract() {
    local url="$1"
    local dest="$2"
    local expected="$3"
    # Stable partial name: an interrupted download resumes with curl -C -.
    local partial="${dest}.partial"
    rm -f "${dest}".partial.*
    log info "downloading extract ${url}"
    curl --progress-bar -fL --retry 8 --retry-all-errors --retry-delay 2 \
        -C - -A "${UA}" -o "${partial}" "${url}"
    local actual
    actual="$(file_md5 "${partial}")"
    if [[ -n "${expected}" && "${actual}" != "${expected}" ]]; then
        rm -f "${partial}"
        log info "checksum mismatch; downloading the extract again"
        curl --progress-bar -fL --retry 8 --retry-all-errors --retry-delay 2 \
            -A "${UA}" -o "${partial}" "${url}"
        actual="$(file_md5 "${partial}")"
        if [[ "${actual}" != "${expected}" ]]; then
            log error "extract checksum does not match the published md5"
            exit 1
        fi
    fi
    mv -f "${partial}" "${dest}"
    printf '%s\n' "${actual}" > "${dest}.md5"
    printf '%s\n' "${url}" > "${dest}.url"
    printf '%s\n' "${actual}"
}

mkdir -p /cache/osm /cache/planetiler/tmp /cache/mapbuild-out
if [[ -d /out && ! -L /out ]]; then
    log info "using mounted output directory"
elif [[ ! -L /out ]]; then
    ln -sfn /cache/mapbuild-out /out
fi
mkdir -p /out

BASE="$(url_basename "${OSM_EXTRACT_URL}")"
DEST="/cache/osm/${BASE}"
log info "extract cache" path="${DEST}" name="${OSM_EXTRACT_NAME}"

EXPECTED=""
if EXPECTED="$(fetch_md5 "${OSM_EXTRACT_URL}")"; then
    :
else
    EXPECTED=""
fi

if [[ -f "${DEST}" && -f "${DEST}.url" ]]; then
    STORED_URL="$(tr -d '\r\n' < "${DEST}.url")"
    STORED_MD5=""
    if [[ -f "${DEST}.md5" ]]; then
        STORED_MD5="$(tr -d '\r\n' < "${DEST}.md5")"
    fi
    if [[ "${STORED_URL}" == "${OSM_EXTRACT_URL}" && -n "${STORED_MD5}" ]]; then
        if [[ -z "${EXPECTED}" || "${STORED_MD5}" == "${EXPECTED}" ]]; then
            if [[ "$(file_md5 "${DEST}")" == "${STORED_MD5}" ]]; then
                MD5="${STORED_MD5}"
                log info "extract cache hit" md5="${MD5}"
            fi
        fi
    fi
fi

if [[ -z "${MD5:-}" ]]; then
    MD5="$(download_extract "${OSM_EXTRACT_URL}" "${DEST}" "${EXPECTED}")"
    log info "extract downloaded" md5="${MD5}" bytes="$(wc -c < "${DEST}" | tr -d ' ')"
fi

ACTION_FILE="$(mktemp)"
python3 /opt/mapbuild/upload.py \
    --extract-md5 "${MD5}" \
    --pmtiles /out/basemap.pmtiles \
    --action-file "${ACTION_FILE}" \
    decide
ACTION="$(tr -d '[:space:]' < "${ACTION_FILE}")"
rm -f "${ACTION_FILE}"

case "${ACTION}" in
    skip)
        log info "extract checksum and planetiler version match the manifest; skipping"
        exit 0
        ;;
    upload)
        log info "local archive matches this extract; uploading without a rebuild"
        ;;
    build)
        rm -f /out/basemap.build.json
        if [[ -z "${JAVA_OPTS:-}" ]]; then
            JAVA_OPTS="-Xmx4g -XX:MaxHeapFreeRatio=40"
        fi
        JAVA_OPTS="${JAVA_OPTS} -Djava.io.tmpdir=/cache/planetiler/tmp"
        set -f
        # shellcheck disable=SC2206
        java_opts=(${JAVA_OPTS})
        extra=()
        if [[ -n "${PLANETILER_ARGS:-}" ]]; then
            # shellcheck disable=SC2206
            extra=(${PLANETILER_ARGS})
        fi
        set +f
        args=(
            --download
            --force
            --osm-path="${DEST}"
            --output=/out/basemap.pmtiles
            --languages="${LANGUAGES}"
            --transliterate=true
        )
        if [[ "${#extra[@]}" -gt 0 ]]; then
            args+=("${extra[@]}")
        fi
        log info "running planetiler" version="${PLANETILER_VERSION}" languages="${LANGUAGES}"
        (
            cd /cache/planetiler
            java "${java_opts[@]}" -jar /opt/planetiler/planetiler.jar "${args[@]}"
        )
        ;;
    *)
        log error "unexpected decision ${ACTION}"
        exit 1
        ;;
esac

python3 /opt/mapbuild/upload.py \
    --extract-md5 "${MD5}" \
    --pmtiles /out/basemap.pmtiles \
    put
log info "basemap published"
