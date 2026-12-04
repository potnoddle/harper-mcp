# syntax=docker/dockerfile:1

FROM rust:1-slim-bookworm AS builder

WORKDIR /app

# Pre-cache dependencies before copying application source
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src tests && \
    echo "fn main() {}" > src/main.rs && \
    cargo build --release --locked && \
    rm -rf src tests

# Build actual release binary
COPY src ./src
COPY tests ./tests
RUN touch src/main.rs && \
    cargo build --release --locked && \
    strip /app/target/release/harper-mcp

FROM debian:bookworm-slim

RUN useradd --create-home --home-dir /home/mcp --shell /usr/sbin/nologin mcp && \
    mkdir -p /workspace && \
    chown mcp:mcp /workspace

COPY --from=builder /app/target/release/harper-mcp /usr/local/bin/harper-mcp

WORKDIR /workspace
USER mcp

EXPOSE 8080

ENTRYPOINT ["/usr/local/bin/harper-mcp"]
