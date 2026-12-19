#!/bin/bash
# Build the offline Hornhoof Trading kit for Apple Silicon.
# Output: target/kit/hornhoof.sh (POSIX sh).
# The ZIP archive is an intermediate payload, never distributed separately.
# Run with bash stack/kit/build-kit.sh (compatible with Bash 3.2).
set -euo pipefail

VERSION="0.3.3"
KIT_LABEL_KEY="app.hornhoof.kit"
KIT_LABEL_VALUE="hornhoof-trading"
IMAGE_TAG="hornhoof-trading:${VERSION}"
KIT_NAME="HornhoofTrading-${VERSION}-macos-arm64"
IMAGE_FILE="hornhoof-trading-${VERSION}.tar.gz"
SIGN_IDENTIFIER="app.hornhoof.launcher"
LAUNCH_SCRIPT="launch.bash"
TEMPLATE_NAME="install.sh.in"
INSTALLER_NAME="hornhoof.sh"
DEFAULT_INSTANCE="${KIT_DEFAULT_INSTANCE:-keel}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
DOCKERFILE="${DOCKERFILE:-${REPO_ROOT}/stack/docker/Dockerfile}"
OUT_DIR="${REPO_ROOT}/target/kit"
TEMPLATE="${SCRIPT_DIR}/${TEMPLATE_NAME}"
FINAL_INSTALLER="${OUT_DIR}/${INSTALLER_NAME}"

die() { echo "Error: $*" >&2; exit 1; }
info() { echo "==> $*"; }

[ "$(uname -s)" = "Darwin" ] || die "Build the kit on macOS."
[ "$(uname -m)" = "arm64" ] || die "Build on Apple Silicon in native arm64 mode."
[[ "$DEFAULT_INSTANCE" =~ ^[a-z][a-z0-9-]{0,31}$ ]] && [[ "$DEFAULT_INSTANCE" != *--* && "$DEFAULT_INSTANCE" != *- ]] || die "Invalid default installation name."
for tool in cargo docker codesign shasum ditto gzip awk base64 tr fold grep sh mktemp; do
  command -v "$tool" >/dev/null 2>&1 || die "Missing command: $tool"
done
[ -f "$DOCKERFILE" ] || die "Missing Dockerfile: $DOCKERFILE"
[ -f "${SCRIPT_DIR}/${LAUNCH_SCRIPT}" ] || die "Missing stack/kit/${LAUNCH_SCRIPT}."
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

info "Building the release launcher for arm64"
( cd "$REPO_ROOT" && cargo build --locked --release -p hornhoof-launcher )
BUILT_BIN="${REPO_ROOT}/target/release/hornhoof-launcher"
[ -f "$BUILT_BIN" ] || die "Missing launcher binary: $BUILT_BIN"

cp "$BUILT_BIN" "${STAGE}/bin/hornhoof-launcher"
chmod 755 "${STAGE}/bin/hornhoof-launcher"
info "Signing the launcher with ad hoc identity ${SIGN_IDENTIFIER}"
codesign --force -s - --identifier "$SIGN_IDENTIFIER" "${STAGE}/bin/hornhoof-launcher"
codesign --verify --strict "${STAGE}/bin/hornhoof-launcher" || die "Signature verification failed."
SIGN_INFO="$(codesign -dv "${STAGE}/bin/hornhoof-launcher" 2>&1 || true)"
case "$SIGN_INFO" in
  *"Identifier=${SIGN_IDENTIFIER}"*) ;;
  *) die "Expected signing identifier ${SIGN_IDENTIFIER}." ;;
esac

# An integration build can repackage a macOS launcher against an already
# verified, exact image. Never silently take the mutable tag as its identity.
if [ -n "${KIT_IMAGE_ID:-}" ]; then
  case "$KIT_IMAGE_ID" in
    sha256:*) ;;
    *) die "Supply a full image ID." ;;
  esac
  info "Checking local image ${IMAGE_TAG}"
else
  info "Building Docker image ${IMAGE_TAG} for linux/arm64"
  docker build --platform linux/arm64 --provenance=false \
  --label "${KIT_LABEL_KEY}=${KIT_LABEL_VALUE}" \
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
[ "$IMAGE_ARCH" = "arm64" ] || die "Expected arm64, found ${IMAGE_ARCH}."

info "Saving and compressing the Docker image"
docker save "$IMAGE_TAG" | gzip -n > "${STAGE}/image/${IMAGE_FILE}"
[ -s "${STAGE}/image/${IMAGE_FILE}" ] || die "The image archive is empty."

info "Calculating image and launcher checksums"
IMAGE_SHA="$(shasum -a 256 "${STAGE}/image/${IMAGE_FILE}" | awk '{print $1}')"
LAUNCHER_SHA="$(shasum -a 256 "${STAGE}/bin/hornhoof-launcher" | awk '{print $1}')"

printf '{\n  "image_id": "%s",\n  "image_sha256": "%s",\n  "launcher_sha256": "%s"\n}\n' \
  "$IMAGE_ID" "$IMAGE_SHA" "$LAUNCHER_SHA" > "${STAGE}/manifest.json"

cp "${SCRIPT_DIR}/${LAUNCH_SCRIPT}" "${STAGE}/${LAUNCH_SCRIPT}"
cp "${SCRIPT_DIR}/README.txt" "${STAGE}/README.txt"
chmod 755 "${STAGE}/${LAUNCH_SCRIPT}"
chmod 644 "${STAGE}/README.txt" "${STAGE}/manifest.json" "${STAGE}/image/${IMAGE_FILE}"

info "Creating the internal ZIP archive"
TMP_ZIP="${WORK}/${KIT_NAME}.zip"
( cd "$WORK" && ditto -c -k --keepParent "$KIT_NAME" "$TMP_ZIP" )
[ -s "$TMP_ZIP" ] || die "Cannot create the ZIP archive."

info "Calculating the ZIP checksum"
ZIP_SHA="$(shasum -a 256 "$TMP_ZIP" | awk '{print $1}')"
case "$ZIP_SHA" in
  [0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]*) ;;
  *) die "Cannot calculate the ZIP checksum." ;;
esac
[ "${#ZIP_SHA}" -eq 64 ] || die "Invalid ZIP checksum length."

info "Encoding the payload as base64 in 76-character lines"
PAYLOAD_FILE="${WORK}/payload.b64"
base64 < "$TMP_ZIP" | tr -d '\r\n' | fold -w 76 | awk '{ print }' > "$PAYLOAD_FILE"
[ -s "$PAYLOAD_FILE" ] || die "The encoded payload is empty."
bad_lines="$(awk 'length($0) > 76 || length($0) == 0 { n++ } END { print n + 0 }' "$PAYLOAD_FILE")"
[ "$bad_lines" = "0" ] || die "Invalid base64 lines: ${bad_lines}"

info "Assembling the installer from ${TEMPLATE_NAME}"
TMP_INSTALLER="${WORK}/${INSTALLER_NAME}"
HH_SHA="$ZIP_SHA" HH_PAYLOAD="$PAYLOAD_FILE" HH_INSTANCE="$DEFAULT_INSTANCE" awk '
  BEGIN { sha = ENVIRON["HH_SHA"]; pf = ENVIRON["HH_PAYLOAD"]; instance = ENVIRON["HH_INSTANCE"] }
  $0 == "@PAYLOAD@" {
    while ((getline line < pf) > 0) print line
    close(pf)
    next
  }
  { gsub(/@SHA256@/, sha); gsub(/@INSTANCE@/, instance); print }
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

# Replace the previous installer only after all checks pass.
mv -f "$TMP_INSTALLER" "$FINAL_INSTALLER"
chmod 755 "$FINAL_INSTALLER"

info "Ready: ${FINAL_INSTALLER}"
echo "image_id:         ${IMAGE_ID}"
echo "image_sha256:     ${IMAGE_SHA}"
echo "launcher_sha256:  ${LAUNCHER_SHA}"
echo "zip_sha256:       ${ZIP_SHA}"
echo "installer_sha256: ${INSTALLER_SHA}"
echo "The installer is ready locally."
