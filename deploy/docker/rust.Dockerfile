FROM rust:1.100.1-bookworm AS chef
RUN cargo install cargo-chef --locked --version 0.1.78
WORKDIR /src

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /src/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json
COPY . .
ARG BIN
RUN cargo build --release --bin "${BIN}" \
    && mkdir -p /out \
    && cp "target/release/${BIN}" /out/service

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=builder /out/service /app/service
COPY --from=builder /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
USER nonroot
ENTRYPOINT ["/app/service"]
