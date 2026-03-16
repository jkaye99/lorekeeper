FROM docker.io/library/rust:1.94-slim-trixie AS builder
WORKDIR /app

COPY . .

RUN cargo build -p lorekeeper --release

FROM docker.io/library/debian:trixie-slim AS runtime
WORKDIR /app

RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates && \
    apt-get clean && \
    rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/lorekeeper .

ENTRYPOINT ["./lorekeeper"]
