FROM eclipse-temurin:21-jre

# Planetiler 0.11 and later require Java 25. 0.10.2 is the newest release
# that still runs on this Java 21 image.
ARG PLANETILER_VERSION=0.10.2
ARG PLANETILER_SHA256=f310bd0413e2e4512b27f4046d418664e8e1d3bf31603c2a70e23de06c167e4d
ARG PMTILES_VERSION=1.31.2
ARG TARGETARCH

ENV DEBIAN_FRONTEND=noninteractive \
    PYTHONDONTWRITEBYTECODE=1 \
    PYTHONUNBUFFERED=1 \
    PLANETILER_VERSION=${PLANETILER_VERSION} \
    AWS_EC2_METADATA_DISABLED=true \
    AWS_REQUEST_CHECKSUM_CALCULATION=when_required \
    AWS_RESPONSE_CHECKSUM_VALIDATION=when_required \
    PATH="/opt/mapbuild/venv/bin:${PATH}"

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        bash \
        ca-certificates \
        curl \
        python3 \
        python3-pip \
        python3-venv \
    && rm -rf /var/lib/apt/lists/*

RUN curl -fsSL -o /tmp/planetiler.jar \
        "https://github.com/onthegomap/planetiler/releases/download/v${PLANETILER_VERSION}/planetiler.jar" \
    && echo "${PLANETILER_SHA256}  /tmp/planetiler.jar" | sha256sum -c - \
    && mkdir -p /opt/planetiler \
    && mv /tmp/planetiler.jar /opt/planetiler/planetiler.jar

RUN set -eu; \
    case "${TARGETARCH}" in \
        amd64) pm_arch=x86_64; pm_sha=3ed7dbf4ec2e6dfe5e25b6f70d1ffc932729f93c86db353bf514dd71010a312f ;; \
        arm64) pm_arch=arm64; pm_sha=f8bd47e7ea866863489cad588fbaf2f31f42e5821f7a03f009b3769f05801cb1 ;; \
        *) echo "unsupported architecture ${TARGETARCH}" >&2; exit 1 ;; \
    esac; \
    curl -fsSL -o /tmp/pmtiles.tgz \
        "https://github.com/protomaps/go-pmtiles/releases/download/v${PMTILES_VERSION}/go-pmtiles_${PMTILES_VERSION}_Linux_${pm_arch}.tar.gz"; \
    echo "${pm_sha}  /tmp/pmtiles.tgz" | sha256sum -c -; \
    tar -xzf /tmp/pmtiles.tgz -C /usr/local/bin pmtiles; \
    rm /tmp/pmtiles.tgz; \
    chmod 755 /usr/local/bin/pmtiles

WORKDIR /opt/mapbuild

COPY requirements.txt .
RUN python3 -m venv /opt/mapbuild/venv \
    && /opt/mapbuild/venv/bin/pip install --no-cache-dir -r requirements.txt

COPY build.sh upload.py pmtiles_meta.py mvt.py ./
# Runs as a non-root user. /cache is created owned by it so a fresh named
# volume inherits that ownership (an existing root-owned volume needs a chown).
RUN chmod 755 /opt/mapbuild/build.sh \
    && useradd --system --uid 10001 --home-dir /nonexistent --shell /usr/sbin/nologin terra \
    && mkdir -p /cache \
    && chown 10001:10001 /cache \
    && ln -s /cache/mapbuild-out /out
USER 10001

ENTRYPOINT ["/opt/mapbuild/build.sh"]
