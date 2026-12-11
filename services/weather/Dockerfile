FROM python:3.12-slim-bookworm
# The eccodes wheel bundles libeccodes, so no apt packages are needed.
WORKDIR /app
COPY requirements.txt /app/requirements.txt
RUN pip install --no-cache-dir -r /app/requirements.txt
COPY bake.py /app/bake.py
ENV WX_OUT=/wx PYTHONUNBUFFERED=1
RUN useradd --system --uid 10001 --home-dir /nonexistent --shell /usr/sbin/nologin terra \
    && mkdir -p /wx && chown 10001:10001 /wx
USER 10001
# CMD, not ENTRYPOINT, so `docker compose run … weather python bake.py --once`
# replaces the process, while `compose up` still loops.
CMD ["python3", "bake.py"]
