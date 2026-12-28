FROM node:22-bookworm AS provider
# The runtime and the installer share the V2 client manifest. Verify both
# archives and executables before copying a client into the runtime layer.
WORKDIR /clients
COPY stack/kit/clients.json .
COPY stack/kit/kimi-package.json /opt/hornhoof/kimi/package.json
COPY stack/kit/clients.mjs .
# No user credentials in the image.
ARG TARGETARCH
RUN node clients.mjs "$TARGETARCH"

FROM debian:12-slim AS base
# adb from backports: the one of Debian 12 itself is version 29. A container of an older image stays with it, so the
# words only a new adb knows are asked of the ADB server itself (shared/phones).
RUN echo "deb http://deb.debian.org/debian bookworm-backports main" > /etc/apt/sources.list.d/backports.list \
 && apt-get update && apt-get install -y --no-install-recommends -t bookworm-backports adb \
 && apt-get install -y --no-install-recommends curl git tmux ca-certificates libstdc++6 \
      python3 python3-venv gcc g++ libc6-dev make pkg-config zip unzip xz-utils bzip2 jq ripgrep patch file procps openssh-client \
 && rm -rf /var/lib/apt/lists/*
COPY --from=provider /usr/local/bin/codex /usr/local/bin/codex-code-mode-host /usr/local/bin/opencode /usr/local/bin/node /usr/local/bin/
COPY --from=provider /opt/hornhoof/ /opt/hornhoof/
COPY --from=provider /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/npm
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
 && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx \
 && ln -s /opt/hornhoof/kimi/main.mjs /usr/local/bin/kimi

# The web files are the same for every architecture: build them on the machine itself.
FROM --platform=$BUILDPLATFORM node:22-bookworm AS web
WORKDIR /build
COPY package.json package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY . .
ARG VITE_HORNHOOF_KIT_ORIGIN
RUN npm run build

# An amd64 server built on an arm64 computer is compiled here by a cross compiler: under emulation it takes many times longer.
FROM --platform=$BUILDPLATFORM rust:1.92-slim-bookworm AS server
ARG TARGETARCH
ARG BUILDARCH
# whisper.cpp and libopus are compiled with the server: CMake, a C++ compiler and libclang for the bindings.
RUN apt-get update && apt-get install -y --no-install-recommends cmake g++ make libclang-dev
# Never for the processor of the build machine alone.
ENV GGML_NATIVE=OFF
RUN case "$BUILDARCH-$TARGETARCH" in \
      arm64-amd64) apt-get update && apt-get install -y --no-install-recommends gcc-x86-64-linux-gnu g++-x86-64-linux-gnu libc6-dev-amd64-cross \
        && rustup target add x86_64-unknown-linux-gnu ;; \
      "$TARGETARCH-$TARGETARCH") ;; \
      *) echo "No cross compiler for $TARGETARCH on $BUILDARCH." >&2; exit 1 ;; \
    esac
ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc CXX_x86_64_unknown_linux_gnu=x86_64-linux-gnu-g++
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY stack/kit/clients.json ./stack/kit/clients.json
COPY src ./src
# Worktrees share /src inside Docker. An older checkout can have newer generated
# routes than the current build script. Reuse dependencies only, under one lock.
# A cache of its own for each architecture: two of them in one folder spoil each other.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,id=hornhoof-target-$TARGETARCH,target=/src/target,sharing=locked \
    TARGET=""; [ "$BUILDARCH" = "$TARGETARCH" ] || TARGET=x86_64-unknown-linux-gnu; \
    [ "$TARGETARCH" != arm64 ] || export GGML_CPU_ARM_ARCH=armv8.2-a+dotprod+fp16; \
    cargo clean --release --locked ${TARGET:+--target $TARGET} -p app-core -p app-platform -p app-server && \
    cargo build --release --locked ${TARGET:+--target $TARGET} -p app-server && \
    cp target/${TARGET:+$TARGET/}release/app-server /app-server

# aicore, the core's program. Its files are not in Git: they come from a folder given to the build,
# `--build-context aicore=FOLDER` with aicore-arm64, aicore-amd64, aicore-LICENSE and aicore-THIRD-PARTY.txt, which
# takes the place of this empty stage. Every release has them.
FROM scratch AS aicore

# No image without the very file the manifest names.
FROM base AS program
ARG TARGETARCH
COPY --from=aicore aicore-$TARGETARCH /aicore
COPY --from=aicore aicore-LICENSE aicore-THIRD-PARTY.txt /licenses/
COPY src/external/inbox/program.json /program.json
RUN echo "$(jq -er ".sha256.$TARGETARCH" /program.json)  /aicore" | sha256sum -c - && chmod 755 /aicore

FROM base AS runtime
LABEL app.hornhoof.kit="hornhoof-trading"
# The commit the image is built from: a release is made only from an image that names it.
ARG HORNHOOF_COMMIT=""
LABEL app.hornhoof.commit="$HORNHOOF_COMMIT"
# A release replaces the server and the web files inside a container. This number goes up when the base image or the
# clients in it must change, and a container with a lower one then asks for a full install.
ENV HORNHOOF_IMAGE=2
# The server's memory after a year of mail: 114 MB instead of 308.
ENV MALLOC_ARENA_MAX=2
# The user's shell is the clients' own (below): Codex takes its commands' shell from here and reads no SHELL.
RUN groupadd --gid 65532 app \
 && useradd --uid 65532 --gid 65532 --no-create-home --home-dir /nonexistent --shell /usr/local/lib/hornhoof/bash app \
 && mkdir -p /app /data/state /var/lib/hornhoof-private \
 && echo "hornhoof-trading" > /data/state/.initialized \
 && chown -R 65532:65532 /data /var/lib/hornhoof-private \
 && chmod -R u+rwX,go-rwx /data /var/lib/hornhoof-private \
# No setuid or setgid program: agents here run what others wrote, and the container has no `no-new-privileges`.
 && find / -xdev -perm /6000 -type f -exec chmod a-s {} +
WORKDIR /app
# Same content-addressed relay binary as Hornhoof V2. Only an explicit
# local-owner action starts a tunnel, and only to the restricted listener.
COPY --from=fatedier/frpc:v0.71.1@sha256:7a0a18bc9c83dc106a7e5213a890f521affdf90d595829c56b0ed8481377d50e /usr/bin/frpc /usr/local/bin/frpc
COPY --from=server /app-server /app/app-server
COPY --from=web /build/dist /app/dist
# Among the web files, so that a release carries it to a ship that takes new versions by itself.
COPY --from=program /aicore /app/dist/aicore
COPY --from=program /licenses /app/dist/licenses
COPY stack/kit/install.sh stack/kit/install.ps1 /app/dist/
COPY src/slices/shared/providers/logic/runtime/bash /usr/local/lib/hornhoof/bash
# They name the release of this version for the kits the ship does not carry.
COPY Cargo.toml /tmp/version.toml
RUN v=$(sed -nE 's/^version = "([0-9.]+)"$/\1/p' /tmp/version.toml) && [ -n "$v" ] \
 && sed -i "s/@VERSION@/$v/g" /app/dist/install.sh /app/dist/install.ps1 && rm /tmp/version.toml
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
