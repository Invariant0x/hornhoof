#!/bin/bash
# Build the Hornhoof Trading kit of one platform: on an Apple Silicon Mac, or on Linux where a Mac's launcher
# comes ready and signed from a Mac (KIT_LAUNCHER, as in github-release.yml).
# KIT_PLATFORM: macos-arm64 (default), macos-amd64, linux-arm64, linux-amd64, windows-amd64 or windows-arm64.
# Both Windows kits carry the same x86_64 launcher: an ARM Windows runs it by itself.
# Output: target/kit/channel/kits/<platform>/ and, for macOS, the offline target/kit/hornhoof.sh.
# The online channel serves the same ZIP separately, without base64 overhead.
# Run with bash stack/kit/build-kit.sh (compatible with Bash 3.2).
set -euo pipefail

KIT_LABEL_KEY="app.hornhoof.kit"
KIT_LABEL_VALUE="hornhoof-trading"
SIGN_IDENTIFIER="app.hornhoof.launcher"
LAUNCH_SCRIPT="launch.bash"
TEMPLATE_NAME="install.sh.in"
INSTALLER_NAME="hornhoof.sh"
DEFAULT_INSTANCE="${KIT_DEFAULT_INSTANCE:-keel}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
# The one place of the version is Cargo.toml.
VERSION="$(sed -nE 's/^version = "([0-9]+\.[0-9]+\.[0-9]+)"$/\1/p' "${REPO_ROOT}/Cargo.toml")"
[ -n "$VERSION" ] || { echo "No version in Cargo.toml." >&2; exit 1; }
PLATFORM="${KIT_PLATFORM:-macos-arm64}"
KIT_NAME="HornhoofTrading-${VERSION}-${PLATFORM}"
IMAGE_FILE="hornhoof-trading-${VERSION}.tar.gz"
DOCKERFILE="${DOCKERFILE:-${REPO_ROOT}/stack/docker/Dockerfile}"
OUT_DIR="${REPO_ROOT}/target/kit"
TEMPLATE="${SCRIPT_DIR}/${TEMPLATE_NAME}"
FINAL_INSTALLER="${OUT_DIR}/${INSTALLER_NAME}"

die() { echo "Error: $*" >&2; exit 1; }
info() { echo "==> $*"; }

case "$PLATFORM" in
  macos-arm64) ARCH=arm64; TRIPLE="" MAC_TARGET=aarch64-apple-darwin ;;
  # An Intel Mac's launcher is built here too: rustup target add x86_64-apple-darwin.
  macos-amd64) ARCH=amd64; TRIPLE="" MAC_TARGET=x86_64-apple-darwin ;;
  linux-arm64) ARCH=arm64; TRIPLE=aarch64-unknown-linux-musl ;;
  linux-amd64) ARCH=amd64; TRIPLE=x86_64-unknown-linux-musl ;;
  windows-amd64) ARCH=amd64; TRIPLE=x86_64-pc-windows-gnu ;;
  windows-arm64) ARCH=arm64; TRIPLE=x86_64-pc-windows-gnu ;;
  *) die "Unknown KIT_PLATFORM: $PLATFORM" ;;
esac
# One name per architecture, so that building one kit does not take the image from under another. The launcher goes by ID.
IMAGE_TAG="hornhoof-trading:${VERSION}-${ARCH}"

[[ "$DEFAULT_INSTANCE" =~ ^[a-z][a-z0-9-]{0,31}$ ]] && [[ "$DEFAULT_INSTANCE" != *--* && "$DEFAULT_INSTANCE" != *- ]] || die "Invalid default installation name."
for tool in docker shasum zip gzip awk base64 tr fold grep sh mktemp; do
  command -v "$tool" >/dev/null 2>&1 || die "Missing command: $tool"
done
# A Mac's launcher is built and signed on a Mac: here, unless it is given.
MAC_BUILD=""
if [ -z "$TRIPLE" ] && [ -z "${KIT_LAUNCHER:-}" ]; then
  MAC_BUILD=1
  command -v cargo >/dev/null 2>&1 && command -v codesign >/dev/null 2>&1 || die "Missing command: cargo or codesign"
fi
[ -f "$DOCKERFILE" ] || die "Missing Dockerfile: $DOCKERFILE"
[ -f "${SCRIPT_DIR}/${LAUNCH_SCRIPT}" ] || die "Missing stack/kit/${LAUNCH_SCRIPT}."
EXE=""; LINKER_NAME=rust-lld; SETUP=true
if [ "${PLATFORM%-*}" = windows ]; then
  EXE=.exe; LINKER_NAME=x86_64-w64-mingw32-gcc
  SETUP="apt-get update -qq && apt-get install -y -qq gcc-mingw-w64-x86-64 >/dev/null"
fi
[ -f "${SCRIPT_DIR}/README.txt" ] || die "Missing stack/kit/README.txt."
[ -f "$TEMPLATE" ] || die "Missing installer template: $TEMPLATE"

# Require exactly one standalone @PAYLOAD@ and at least one @SHA256@.
payload_lines="$(grep -c -x -F '@PAYLOAD@' "$TEMPLATE" || true)"
payload_any="$(grep -c -F '@PAYLOAD@' "$TEMPLATE" || true)"
sha_any="$(grep -c -F '@SHA256@' "$TEMPLATE" || true)"
[ "$payload_lines" = "1" ] || die "Expected one @PAYLOAD@ line. Found ${payload_lines}."
[ "$payload_any" = "1" ] || die "Use @PAYLOAD@ exactly once on its own line."
[ "$sha_any" -ge 1 ] || die "Missing @SHA256@ in the installer template."

docker info >/dev/null 2>&1 || die "Start Docker Desktop and try again."
[ -z "${KIT_IMAGE_ID:-}" ] || docker tag "$KIT_IMAGE_ID" "$IMAGE_TAG" || die "No local image ${KIT_IMAGE_ID}."

# Reuse an existing tag only when the image belongs to this kit.
if docker image inspect "$IMAGE_TAG" >/dev/null 2>&1; then
  existing_label="$(docker image inspect --format "{{ index .Config.Labels \"${KIT_LABEL_KEY}\" }}" "$IMAGE_TAG" 2>/dev/null || true)"
  if [ "$existing_label" != "$KIT_LABEL_VALUE" ]; then
    die "Image ${IMAGE_TAG} has ${KIT_LABEL_KEY}='${existing_label}'. Expected '${KIT_LABEL_VALUE}'."
  fi
fi

mkdir -p "$OUT_DIR"
WORK="$(mktemp -d "${OUT_DIR}/.work.XXXXXX")"
# Remove only the temporary folder created by this build.
cleanup() {
  case "$WORK" in
    "${OUT_DIR}"/.work.?*) rm -rf -- "$WORK" ;;
  esac
}
trap cleanup EXIT

STAGE="${WORK}/${KIT_NAME}"
mkdir -p "${STAGE}/bin" "${STAGE}/image"

info "Building the release launcher for ${PLATFORM}"
if [ -n "$MAC_BUILD" ]; then
  ( cd "$REPO_ROOT" && cargo build --locked --release --target "$MAC_TARGET" -p hornhoof-launcher )
  cp "${CARGO_TARGET_DIR:-${REPO_ROOT}/target}/$MAC_TARGET/release/hornhoof-launcher" "${STAGE}/bin/hornhoof-launcher"
elif [ -z "$TRIPLE" ]; then
  cp "$KIT_LAUNCHER" "${STAGE}/bin/hornhoof-launcher"
else
  # In a Linux container, static with musl, so that it starts on an old distribution too.
  LINKER="CARGO_TARGET_$(printf '%s' "$TRIPLE" | tr 'a-z-' 'A-Z_')_LINKER"
  docker run --rm -v "$REPO_ROOT:/src:ro" -v "${STAGE}/bin:/out" -w /src \
    -e CARGO_TARGET_DIR=/tmp/target -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}" -e "$LINKER=$LINKER_NAME" \
    rust:1.92-slim-bookworm sh -c "$SETUP && rustup target add $TRIPLE &&
      cargo build --locked --release --target $TRIPLE -p hornhoof-launcher &&
      cp /tmp/target/$TRIPLE/release/hornhoof-launcher$EXE /out/ && chown $(id -u):$(id -g) /out/*"
fi
LAUNCHER="${STAGE}/bin/hornhoof-launcher${EXE}"
[ -f "$LAUNCHER" ] || die "Missing launcher binary."
chmod 755 "$LAUNCHER"
if [ -n "$MAC_BUILD" ]; then
info "Signing the launcher with ad hoc identity ${SIGN_IDENTIFIER}"
codesign --force -s - --identifier "$SIGN_IDENTIFIER" "${STAGE}/bin/hornhoof-launcher"
codesign --verify --strict "${STAGE}/bin/hornhoof-launcher" || die "Signature verification failed."
SIGN_INFO="$(codesign -dv "${STAGE}/bin/hornhoof-launcher" 2>&1 || true)"
case "$SIGN_INFO" in
  *"Identifier=${SIGN_IDENTIFIER}"*) ;;
  *) die "Expected signing identifier ${SIGN_IDENTIFIER}." ;;
esac
fi

# An integration build can repackage a macOS launcher against an already
# verified, exact image. Never silently take the mutable tag as its identity.
if [ -n "${KIT_IMAGE_ID:-}" ]; then
  case "$KIT_IMAGE_ID" in
    sha256:*) ;;
    *) die "Supply a full image ID." ;;
  esac
  info "Checking local image ${IMAGE_TAG}"
else
  info "Building Docker image ${IMAGE_TAG} for linux/${ARCH}"
  # A tree with changes is no commit: the image then names none, and release.sh refuses it.
  CHANGES="$(git -C "$REPO_ROOT" status --porcelain)" || CHANGES=unknown
  COMMIT=""
  [ -n "$CHANGES" ] || COMMIT="$(git -C "$REPO_ROOT" rev-parse HEAD)"
  node "${SCRIPT_DIR}/core.mjs" "${OUT_DIR}/core" "$ARCH"
  docker build --platform "linux/${ARCH}" --provenance=false \
  --build-context "aicore=${OUT_DIR}/core" \
  --label "app.hornhoof.version=${VERSION}" \
  --label "${KIT_LABEL_KEY}=${KIT_LABEL_VALUE}" \
  --build-arg HORNHOOF_COMMIT="$COMMIT" \
  -f "$DOCKERFILE" -t "$IMAGE_TAG" "$REPO_ROOT"
fi
IMAGE_ID="$(docker image inspect --format '{{.Id}}' "$IMAGE_TAG")"
if [ -n "${KIT_IMAGE_ID:-}" ] && [ "$KIT_IMAGE_ID" != "$IMAGE_ID" ]; then
  die "The local image ID does not match KIT_IMAGE_ID."
fi
case "$IMAGE_ID" in
  sha256:*) ;;
  *) die "Unexpected image ID: $IMAGE_ID" ;;
esac
IMAGE_ARCH="$(docker image inspect --format '{{.Architecture}}' "$IMAGE_TAG")"
[ "$IMAGE_ARCH" = "$ARCH" ] || die "Expected ${ARCH}, found ${IMAGE_ARCH}."

info "Saving and compressing the Docker image"
docker save "$IMAGE_TAG" | gzip -n > "${STAGE}/image/${IMAGE_FILE}"
[ -s "${STAGE}/image/${IMAGE_FILE}" ] || die "The image archive is empty."

info "Calculating image and launcher checksums"
IMAGE_SHA="$(shasum -a 256 "${STAGE}/image/${IMAGE_FILE}" | awk '{print $1}')"
LAUNCHER_SHA="$(shasum -a 256 "$LAUNCHER" | awk '{print $1}')"

# Docker's classic store addresses the same image by its config, which the archive names.
IMAGE_CONFIG="$(tar -xzOf "${STAGE}/image/${IMAGE_FILE}" manifest.json |
  sed -nE 's/.*"Config"[[:space:]]*:[[:space:]]*"(blobs\/sha256\/)?([0-9a-f]{64})(\.json)?".*/sha256:\2/p')"
[[ "$IMAGE_CONFIG" =~ ^sha256:[0-9a-f]{64}$ ]] || die "Invalid Docker archive identity."
printf '{\n  "image_id": "%s",\n  "image_config": "%s",\n  "image_sha256": "%s",\n  "launcher_sha256": "%s"\n}\n' \
  "$IMAGE_ID" "$IMAGE_CONFIG" "$IMAGE_SHA" "$LAUNCHER_SHA" > "${STAGE}/manifest.json"

# Windows starts the launcher itself, from the installer.
[ -n "$EXE" ] || { cp "${SCRIPT_DIR}/${LAUNCH_SCRIPT}" "${STAGE}/${LAUNCH_SCRIPT}" && chmod 755 "${STAGE}/${LAUNCH_SCRIPT}"; }
cp "${SCRIPT_DIR}/README.txt" "${STAGE}/README.txt"
chmod 644 "${STAGE}/README.txt" "${STAGE}/manifest.json" "${STAGE}/image/${IMAGE_FILE}"

info "Creating the internal ZIP archive"
TMP_ZIP="${WORK}/${KIT_NAME}.zip"
( cd "$WORK" && zip -q -r -y "$TMP_ZIP" "$KIT_NAME" )
[ -s "$TMP_ZIP" ] || die "Cannot create the ZIP archive."

info "Calculating the ZIP checksum"
ZIP_SHA="$(shasum -a 256 "$TMP_ZIP" | awk '{print $1}')"
case "$ZIP_SHA" in
  [0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]*) ;;
  *) die "Cannot calculate the ZIP checksum." ;;
esac
[ "${#ZIP_SHA}" -eq 64 ] || die "Invalid ZIP checksum length."

# The offline installer carries the ZIP inside itself; only the Mac has one.
if [ "$PLATFORM" = macos-arm64 ]; then
info "Encoding the payload as base64 in 76-character lines"
PAYLOAD_FILE="${WORK}/payload.b64"
base64 < "$TMP_ZIP" | tr -d '\r\n' | fold -w 76 | awk '{ print }' > "$PAYLOAD_FILE"
[ -s "$PAYLOAD_FILE" ] || die "The encoded payload is empty."
bad_lines="$(awk 'length($0) > 76 || length($0) == 0 { n++ } END { print n + 0 }' "$PAYLOAD_FILE")"
[ "$bad_lines" = "0" ] || die "Invalid base64 lines: ${bad_lines}"

info "Assembling the installer from ${TEMPLATE_NAME}"
TMP_INSTALLER="${WORK}/${INSTALLER_NAME}"
HH_VERSION="$VERSION" HH_SHA="$ZIP_SHA" HH_PAYLOAD="$PAYLOAD_FILE" HH_INSTANCE="$DEFAULT_INSTANCE" awk '
  BEGIN { sha = ENVIRON["HH_SHA"]; pf = ENVIRON["HH_PAYLOAD"]; instance = ENVIRON["HH_INSTANCE"] }
  $0 == "@PAYLOAD@" {
    while ((getline line < pf) > 0) print line
    close(pf)
    next
  }
  { gsub(/@VERSION@/, ENVIRON["HH_VERSION"]); gsub(/@SHA256@/, sha); gsub(/@INSTANCE@/, instance); gsub(/@ARCHIVE@/, ""); print }
' "$TEMPLATE" > "$TMP_INSTALLER"
[ -s "$TMP_INSTALLER" ] || die "Cannot create the installer."

if grep -q -F '@SHA256@' "$TMP_INSTALLER" || grep -q -F '@PAYLOAD@' "$TMP_INSTALLER"; then
  die "Unresolved template markers in the installer."
fi
grep -q -F "$ZIP_SHA" "$TMP_INSTALLER" || die "Missing archive checksum in the installer."

# Always end the installer with a newline.
if [ -n "$(tail -c 1 "$TMP_INSTALLER")" ]; then
  printf '\n' >> "$TMP_INSTALLER"
fi

info "Checking installer syntax"
sh -n "$TMP_INSTALLER" || die "The installer failed sh -n."
chmod 755 "$TMP_INSTALLER"

INSTALLER_SHA="$(shasum -a 256 "$TMP_INSTALLER" | awk '{print $1}')"
[ "${#INSTALLER_SHA}" -eq 64 ] || die "Cannot calculate the installer checksum."
echo "installer_sha256: ${INSTALLER_SHA}"

# Replace the previous installer only after all checks pass.
mv -f "$TMP_INSTALLER" "$FINAL_INSTALLER"
chmod 755 "$FINAL_INSTALLER"
fi

info "Preparing the online installer for ${PLATFORM}"
KIT_PLATFORM="$PLATFORM" bash "$SCRIPT_DIR/channel.sh" "$TMP_ZIP" "$ZIP_SHA" "$OUT_DIR/channel"
info "Ready: ${OUT_DIR}/channel/kits/${PLATFORM}"
echo "image_id:         ${IMAGE_ID}"
echo "image_sha256:     ${IMAGE_SHA}"
echo "launcher_sha256:  ${LAUNCHER_SHA}"
echo "zip_sha256:       ${ZIP_SHA}"
