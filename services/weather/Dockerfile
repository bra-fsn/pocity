FROM python:3.12-slim-bookworm
# The eccodes wheel bundles libeccodes (eccodeslib), so no apt packages are needed.
RUN pip install --no-cache-dir eccodes numpy Pillow
WORKDIR /app
COPY bake.py /app/bake.py
ENV WX_OUT=/wx PYTHONUNBUFFERED=1
ENTRYPOINT ["python3", "/app/bake.py"]
