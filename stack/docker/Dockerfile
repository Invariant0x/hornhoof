FROM node:22-bookworm AS provider
# Hornhoof B04. Pin the official arm64 Codex client. No user credentials in the image.
RUN curl -fsSL --retry 3 https://registry.npmjs.org/@openai/codex/-/codex-0.175.0-linux-arm64.tgz -o /tmp/codex.tgz \
 && echo "7acd68a257913d62da95f547c90f5cfe6cab14c4c23e174186a6035f90217423  /tmp/codex.tgz" | sha256sum -c - \
 && tar xOf /tmp/codex.tgz package/vendor/aarch64-unknown-linux-musl/bin/codex > /usr/local/bin/codex \
 && echo "923388e6efdfe5aad451cbbbbbdb6942e4cb56d760f440a7c412ace24e77a752  /usr/local/bin/codex" | sha256sum -c - \
 && chmod 755 /usr/local/bin/codex && rm /tmp/codex.tgz
RUN curl -fsSL --retry 3 https://registry.npmjs.org/@anthropic-ai/claude-code-linux-arm64/-/claude-code-linux-arm64-2.1.341.tgz -o /tmp/claude.tgz \
 && echo "d7845203e07d7121e17eaa5a00f04e5009d1339a51df973fb3f6cc8370aaec14  /tmp/claude.tgz" | sha256sum -c - \
 && tar xOf /tmp/claude.tgz package/claude > /usr/local/bin/claude \
 && echo "b406fb810df10643416b6699bcab0c64a4bb6c7a766b5c09a591ae0f7d3f6b91  /usr/local/bin/claude" | sha256sum -c - \
 && chmod 755 /usr/local/bin/claude && rm /tmp/claude.tgz

# The runtime and the installer share the V2 client manifest. Verify both
# archives and executables before copying a client into the runtime layer.
WORKDIR /clients
COPY stack/kit/clients.json .
COPY stack/kit/kimi-package.json /opt/hornhoof/kimi/package.json
COPY stack/kit/clients.mjs .
RUN node clients.mjs

FROM debian:12-slim AS base
RUN apt-get update && apt-get install -y --no-install-recommends adb tmux ca-certificates libstdc++6 \
 && rm -rf /var/lib/apt/lists/*
COPY --from=provider /usr/local/bin/claude /usr/local/bin/codex /usr/local/bin/opencode /usr/local/bin/node /usr/local/bin/antigravity /usr/local/bin/
COPY --from=provider /opt/hornhoof/ /opt/hornhoof/

FROM node:22-bookworm AS web
WORKDIR /build
COPY package.json package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY . .
RUN npm run build

FROM rust:1.92-slim-bookworm AS server
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target cargo build --release --locked -p app-server && cp target/release/app-server /app-server

FROM base AS runtime
LABEL app.hornhoof.kit="hornhoof-trading"
RUN groupadd --gid 65532 app \
 && useradd --uid 65532 --gid 65532 --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin app \
 && mkdir -p /app /data/state /var/lib/hornhoof-private \
 && echo "hornhoof-trading" > /data/state/.initialized \
 && chown -R 65532:65532 /data /var/lib/hornhoof-private \
 && chmod -R u+rwX,go-rwx /data /var/lib/hornhoof-private
WORKDIR /app
# Same content-addressed relay binary as Hornhoof V2. Only an explicit
# local-owner action starts a tunnel, and only to the restricted listener.
COPY --from=fatedier/frpc:v0.71.1@sha256:7a0a18bc9c83dc106a7e5213a890f521affdf90d595829c56b0ed8481377d50e /usr/bin/frpc /usr/local/bin/frpc
COPY --from=server /app-server /app/app-server
COPY --from=web /build/dist /app/dist
ENV APP_BIND=0.0.0.0 \
    APP_PORT=8080 \
    APP_DIST=/app/dist \
    HORNHOOF_PRIVATE_DIR=/var/lib/hornhoof-private \
    APP_DATA_DIR=/data \
    APP_DATA_QUOTA_BYTES=21474836480
VOLUME ["/data", "/var/lib/hornhoof-private"]
EXPOSE 8080
USER 65532:65532
ENTRYPOINT ["/app/app-server"]
