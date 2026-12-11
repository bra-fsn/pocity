FROM rust:1.100.1-bookworm

RUN cargo install sqlx-cli --version 0.8.6 --locked \
        --no-default-features --features rustls,postgres \
    && useradd --create-home --uid 65532 migrate

WORKDIR /db
USER migrate
ENTRYPOINT ["sqlx"]
CMD ["migrate", "run", "--source", "/db/migrations"]
