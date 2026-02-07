FROM rust:1-bookworm AS builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl pkg-config libssl-dev binaryen \
    && rm -rf /var/lib/apt/lists/*

RUN rustup target add wasm32-unknown-unknown
RUN cargo install --locked trunk

WORKDIR /workspace

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY docs ./docs
COPY README.md ./

RUN cargo build --release -p mch
RUN cd crates/mch-web && trunk build --release

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates bash \
    && rm -rf /var/lib/apt/lists/*

RUN useradd --create-home --uid 10001 --shell /bin/bash mch

WORKDIR /app

COPY --from=builder /workspace/target/release/mch /app/mch
COPY --from=builder /workspace/crates/mch-web/dist /app/web-dist
COPY docker/entrypoint.sh /app/entrypoint.sh

RUN chmod +x /app/entrypoint.sh \
    && mkdir -p /app/data \
    && chown -R mch:mch /app

USER mch

ENV MCH_DATA_DIR=/app/data \
    MCH_WEB_DIST=/app/web-dist \
    MCH_BIND=0.0.0.0:3030 \
    RUST_LOG=mch=info,mchd=info

EXPOSE 3030
VOLUME ["/app/data"]

ENTRYPOINT ["/app/entrypoint.sh"]
