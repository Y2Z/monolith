# Development, build, and runtime images for monolith:
#   docker build --target dev -t y2z/monolith:dev .   (isolated dev/test toolchain)
#   docker build -t y2z/monolith .                    (minimal runtime image)

FROM rust:1-bookworm AS dev

RUN rustup component add rustfmt clippy

# GUI build headers, man-page linter, and headless Firefox for -B system tests
RUN apt-get update && apt-get install -y --no-install-recommends \
    firefox-esr \
    libegl1-mesa-dev \
    libgl1-mesa-dev \
    libgtk-3-dev \
    libwayland-dev \
    libx11-dev \
    libxcb1-dev \
    libxkbcommon-dev \
    make \
    mandoc \
    pkg-config \
    && rm -rf /var/lib/apt/lists/*

ENV CARGO_HOME=/usr/local/cargo \
    CARGO_TARGET_DIR=/target \
    HOME=/tmp

WORKDIR /src/monolith

# Pre-fetch all crates listed in Cargo.lock so container builds and tests can run with --network=none
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src \
    && touch src/lib.rs \
    && echo "fn main() {}" > src/main.rs \
    && cargo fetch --locked \
    && rm -rf src \
    && mkdir -p /target \
    && chmod 1777 /target /tmp \
    && chmod -R a+rwX /usr/local/cargo

CMD ["make", "TEST"]


FROM dev AS builder

COPY . .
RUN cargo build --release --locked --offline


FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /out \
    && chmod 1777 /out

COPY --from=builder /target/release/monolith /usr/local/bin/monolith

USER nobody
WORKDIR /out
ENTRYPOINT ["/usr/local/bin/monolith"]
