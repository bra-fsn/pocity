FROM python:3.12-slim-bookworm

WORKDIR /app
COPY requirements.txt .
RUN pip install --no-cache-dir -r requirements.txt
COPY reality ./reality
COPY docker-entrypoint.py /docker-entrypoint.py

ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    PYTHONPATH=/app

RUN useradd --system --uid 10001 --home-dir /nonexistent --shell /usr/sbin/nologin terra
USER 10001
ENTRYPOINT ["python", "/docker-entrypoint.py"]
CMD ["loop"]
