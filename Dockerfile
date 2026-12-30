# syntax=docker/dockerfile:1

FROM node:26-bookworm AS frontend
WORKDIR /src/apps/web
COPY apps/web/package.json apps/web/package-lock.json ./
RUN npm ci
COPY apps/web/ ./
COPY scripts/third_party_licenses.py /src/scripts/
RUN npm run build \
    && cd /src && python3 scripts/third_party_licenses.py npm > /licenses-npm.txt

FROM rust:bookworm AS backend
WORKDIR /src
COPY rust-toolchain.toml Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY apps/server ./apps/server
COPY scripts/third_party_licenses.py ./scripts/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    rustup show && cargo build --release -p kinworth-server \
    && mkdir -p /out \
    && cp /src/target/release/kinworth-server /out/kinworth-server \
    && python3 scripts/third_party_licenses.py cargo > /out/licenses-cargo.txt

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --home /data --shell /usr/sbin/nologin kinworth \
    && mkdir -p /data /usr/share/kinworth/static \
    && chown kinworth:kinworth /data
COPY --from=backend /out/kinworth-server /usr/local/bin/kinworth-server
COPY --from=frontend /src/apps/web/dist /usr/share/kinworth/static
COPY LICENSE NOTICE /usr/share/doc/kinworth/
COPY --from=backend /out/licenses-cargo.txt /usr/share/doc/kinworth/
COPY --from=frontend /licenses-npm.txt /usr/share/doc/kinworth/
ENV KINWORTH_DB_PATH=/data/kinworth.db
ENV KINWORTH_BIND=0.0.0.0:8080
ENV KINWORTH_STATIC_DIR=/usr/share/kinworth/static
USER kinworth
EXPOSE 8080
VOLUME ["/data"]
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD ["/usr/local/bin/kinworth-server", "--healthcheck"]
ENTRYPOINT ["/usr/local/bin/kinworth-server"]
