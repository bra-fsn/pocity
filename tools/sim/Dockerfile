FROM python:3.12-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends tzdata \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY requirements.txt .
RUN pip install --no-cache-dir -r requirements.txt
COPY sim ./sim
COPY scenarios ./scenarios

ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    MPLCONFIGDIR=/tmp/mpl \
    API_BASE=http://edge/api/v1 \
    MAILPIT_URL=http://mailpit:8025 \
    WORLD_BASE=http://edge \
    METRICS_URL=http://api:9100/metrics \
    SIM_OUT=/out \
    TZ=UTC

RUN useradd --system --uid 10001 --home-dir /nonexistent --shell /usr/sbin/nologin terra \
    && mkdir -p /out /tmp/mpl && chown 10001:10001 /out \
    && chmod 1777 /tmp/mpl
USER 10001
ENTRYPOINT ["python", "-m", "sim"]
