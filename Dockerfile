# syntax=docker/dockerfile:1

FROM node:26-bookworm@sha256:46b1474ea201f33d5e7e48161021d9951de265d886ec0e638ebfb430ac3e84be AS frontend
WORKDIR /src/apps/web
COPY apps/web/package.json apps/web/package-lock.json ./
RUN npm ci
COPY apps/web/ ./
COPY scripts/third_party_licenses.py /src/scripts/
RUN npm run build \
    && cd /src && python3 scripts/third_party_licenses.py npm > /licenses-npm.txt

# Native musl toolchains on amd64 and arm64 keep the runtime image free of a
# libc and of package-manager CVEs. SQLCipher and vendored OpenSSL need a C
# compiler, Perl, make, and CMake.
FROM rust:bookworm@sha256:2c873f08f668851095c2df73442a1a3097ba696d5a3ad46b05b52b69cf6b2e19 AS backend
WORKDIR /src
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates \
        cmake \
        file \
        make \
        musl-tools \
        perl \
    && rm -rf /var/lib/apt/lists/*
COPY rust-toolchain.toml Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY apps/server ./apps/server
COPY scripts/third_party_licenses.py ./scripts/
ARG TARGETARCH
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    set -eu; \
    arch="${TARGETARCH:-}"; \
    if [ -z "${arch}" ]; then \
      case "$(uname -m)" in \
        x86_64) arch=amd64 ;; \
        aarch64|arm64) arch=arm64 ;; \
        *) echo "unsupported machine: $(uname -m)" >&2; exit 1 ;; \
      esac; \
    fi; \
    case "${arch}" in \
      amd64) target=x86_64-unknown-linux-musl ;; \
      arm64) target=aarch64-unknown-linux-musl ;; \
      *) echo "unsupported architecture: ${arch}" >&2; exit 1 ;; \
    esac; \
    rustup show; \
    rustup target add "${target}"; \
    # musl-gcc compiles the C libraries. Leaving it as the Rust linker drops
    # static PIE and produces a binary that needs ld-musl at runtime.
    export CC_x86_64_unknown_linux_musl=musl-gcc; \
    export CC_aarch64_unknown_linux_musl=musl-gcc; \
    export RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+crt-static"; \
    cargo build --release -p kinworth-server --target "${target}"; \
    mkdir -p /out/data /out/root/tmp; \
    cp "/src/target/${target}/release/kinworth-server" /out/kinworth-server; \
    file /out/kinworth-server; \
    file /out/kinworth-server | grep -Eq 'static-pie linked|statically linked'; \
    python3 scripts/third_party_licenses.py cargo > /out/licenses-cargo.txt; \
    chown 999:999 /out/data; \
    chmod 1777 /out/root/tmp

# Empty runtime: no OS packages. Time zones come from chrono-tz, so zoneinfo
# is omitted. Numeric 999:999 matches the previous Debian system user so
# existing /data volumes stay writable.
FROM scratch AS runtime
COPY --from=backend /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=backend /out/kinworth-server /usr/local/bin/kinworth-server
COPY --from=frontend /src/apps/web/dist /usr/share/kinworth/static
COPY LICENSE NOTICE /usr/share/doc/kinworth/
COPY --from=backend /out/licenses-cargo.txt /usr/share/doc/kinworth/
COPY --from=frontend /licenses-npm.txt /usr/share/doc/kinworth/
COPY --from=backend --chown=999:999 /out/data /data
COPY --from=backend /out/root/ /
ENV KINWORTH_DB_PATH=/data/kinworth.db
ENV KINWORTH_BIND=0.0.0.0:8080
ENV KINWORTH_STATIC_DIR=/usr/share/kinworth/static
USER 999:999
EXPOSE 8080
VOLUME ["/data"]
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD ["/usr/local/bin/kinworth-server", "--healthcheck"]
ENTRYPOINT ["/usr/local/bin/kinworth-server"]
