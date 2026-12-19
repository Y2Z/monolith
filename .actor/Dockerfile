# Build Monolith v3 from source and package it for the Apify platform
FROM rust:1-bookworm AS builder

WORKDIR /src/monolith
COPY Cargo.toml Cargo.lock build.rs LICENSE README.md ./
COPY src ./src
COPY assets ./assets
COPY man ./man

RUN cargo build --release --locked


FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
    bash \
    ca-certificates \
    curl \
    firefox-esr \
    jq \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /src/monolith/target/release/monolith /usr/local/bin/monolith
COPY .actor/bin/actor.sh /usr/local/bin/monolith-actor
RUN chmod +x /usr/local/bin/monolith-actor

ENV MONOLITH_BROWSER_NO_WINDOW=1 \
    HOME=/tmp

WORKDIR /tmp
CMD ["/usr/local/bin/monolith-actor"]
