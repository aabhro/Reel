FROM rust:1-bookworm AS builder

RUN rustup target add wasm32-unknown-unknown \
    && cargo install dioxus-cli --locked

WORKDIR /app
COPY rust ./rust
WORKDIR /app/rust

RUN dx build --platform web --release --out-dir dist \
    && cargo build --release

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=builder /app/rust/target/release/reel-rust /usr/local/bin/reel-rust
COPY --from=builder /app/rust/dist /app/dist

ENV HOST=0.0.0.0 \
    PORT=8080 \
    REEL_STATIC_DIR=/app/dist

EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/reel-rust"]