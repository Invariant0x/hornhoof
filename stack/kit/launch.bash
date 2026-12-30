#!/bin/bash
# Start the local kit on macOS 13+ or Linux (arm64 / amd64).
# Verifies launcher checksum before execution and guides Docker setup with retry.
OS_NAME="$(uname -s 2>/dev/null || echo unknown)"
ARCH_NAME="$(uname -m 2>/dev/null || echo unknown)"
if [ "$OS_NAME" = "Darwin" ]; then
  export PATH="${HORNHOOF_EXTRA_PATH:+${HORNHOOF_EXTRA_PATH}:}/Applications/Docker.app/Contents/Resources/bin:/usr/bin:/bin:/usr/sbin:/sbin"
else
  export PATH="${HORNHOOF_EXTRA_PATH:+${HORNHOOF_EXTRA_PATH}:}/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:/snap/bin"
fi
hash -r
unset DOCKER_TLS_VERIFY DOCKER_CERT_PATH
# Preserve only a strictly local Unix socket DOCKER_HOST (e.g. rootless Docker, Colima, Rancher);
# clear any remote or malformed DOCKER_HOST before probing.
case "${DOCKER_HOST:-}" in
  unix:///*) ;;
  *) unset DOCKER_HOST ;;
esac
# Keep DOCKER_CONTEXT only if it has a safe non-flag name; its endpoint is verified to be local unix:///* once docker is found.
case "${DOCKER_CONTEXT:-}" in
  ""|-*|*[!A-Za-z0-9._-]*) unset DOCKER_CONTEXT ;;
esac

DOCKER_APP="/Applications/Docker.app"
DOCKER_DEADLINE_SECONDS="${HORNHOOF_DOCKER_DEADLINE:-120}"
DOCKER_URL="https://www.docker.com/products/docker-desktop/"
ROOT="$(cd "$(dirname "$0")" && pwd -P)" || exit 1
LAUNCHER="$ROOT/bin/hornhoof-launcher"
MANIFEST="$ROOT/manifest.json"

QUIET=0
if [ "${1-}" = login ] && [ "${HORNHOOF_NO_OPEN-}" = 1 ]; then QUIET=1; fi
AMBER=""
RESET=""
if [ -t 1 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-}" != "dumb" ]; then
  AMBER=$'\033[38;5;178m'
  RESET=$'\033[0m'
fi

fail() {
  printf '\nError: %s\n' "$1" >&2
  exit "${2:-1}"
}

info() {
  [ "$QUIET" = 0 ] || return 0
  printf "$@"
}

stage() {
  info '\n%s%s%s\n' "$AMBER" "$1" "$RESET"
}

now() {
  date +%s
}

find_docker_bin() {
  case "${HORNHOOF_DOCKER_BIN:-}" in
    /*)
      if [ -f "${HORNHOOF_DOCKER_BIN}" ] && [ -x "${HORNHOOF_DOCKER_BIN}" ]; then
        printf '%s' "$HORNHOOF_DOCKER_BIN"
        return 0
      fi
      ;;
  esac
  if [ "$OS_NAME" = "Darwin" ] && [ -x "$DOCKER_APP/Contents/Resources/bin/docker" ]; then
    printf '%s' "$DOCKER_APP/Contents/Resources/bin/docker"
    return 0
  fi
  command -v docker 2>/dev/null && return 0
  # Homebrew, which colima comes by, puts docker where the PATH set above does not look.
  if [ "$OS_NAME" = "Darwin" ]; then
    local bin
    for bin in /usr/local/bin/docker /opt/homebrew/bin/docker; do
      [ -x "$bin" ] && printf '%s' "$bin" && return 0
    done
  fi
  return 1
}

read_launcher_sha() {
  if [ "$OS_NAME" = "Darwin" ] && [ -x /usr/bin/plutil ]; then
    /usr/bin/plutil -extract launcher_sha256 raw -o - "$MANIFEST" 2>/dev/null && return 0
  fi
  if command -v python3 >/dev/null 2>&1; then
    python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["launcher_sha256"])' "$MANIFEST" 2>/dev/null && return 0
  fi
  awk '{
    if (match($0, /"launcher_sha256"[[:space:]]*:[[:space:]]*"[^"]+"/)) {
      s = substr($0, RSTART, RLENGTH)
      sub(/^"launcher_sha256"[[:space:]]*:[[:space:]]*"/, "", s)
      sub(/"$/, "", s)
      print s
      exit
    }
  }' "$MANIFEST" 2>/dev/null
}

calc_sha256() {
  if [ -x /usr/bin/shasum ]; then
    /usr/bin/shasum -a 256 "$1" | awk '{print $1}'
  elif command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    openssl dgst -sha256 "$1" | awk '{print $NF}'
  fi
}

# 0: Docker answers. 124: it had not answered within the limit. Anything else: it said no.
docker_probe() {
  local bin="$1" limit="$2" pid i=0
  "$bin" info >/dev/null 2>&1 &
  pid=$!
  while kill -0 "$pid" 2>/dev/null; do
    if [ "$i" -ge "$limit" ]; then
      kill -9 "$pid" 2>/dev/null
      wait "$pid" 2>/dev/null
      return 124
    fi
    sleep 1
    i=$((i + 1))
  done
  wait "$pid"
}

print_docker_guide() {
  if [ "$OS_NAME" = "Darwin" ]; then
    printf '%s\n' "Docker Desktop is missing on macOS.
  1. Visit $DOCKER_URL
  2. Download Docker Desktop for Mac ($ARCH_NAME).
  3. Open the disk image and drag Docker to Applications.
  4. Start Docker Desktop and complete setup." >&2
  else
    printf '%s\n' "Docker Engine is missing or not running on Linux.
  1. Visit $DOCKER_URL (or install docker.io / docker-ce via your package manager).
  2. Start the Docker daemon (e.g. sudo systemctl start docker).
  3. Ensure your user has access to the local Docker Unix socket." >&2
  fi
}

info '%sHORNHOOF%s\n' "$AMBER" "$RESET"
info 'Local installation | %s (%s)\n' "$OS_NAME" "$ARCH_NAME"

stage "1 of 4  Checking this machine"
case "$OS_NAME" in
  Darwin)
    MACOS_VERSION="$(/usr/bin/sw_vers -productVersion 2>/dev/null)"
    MACOS_MAJOR="${MACOS_VERSION%%.*}"
    case "$MACOS_MAJOR" in
      ""|*[!0-9]*) fail "Cannot detect your macOS version." ;;
    esac
    [ "$MACOS_MAJOR" -ge 13 ] || fail "macOS 13 or later required. Found $MACOS_VERSION."
    info 'macOS %s (%s) is supported.\n' "$MACOS_VERSION" "$ARCH_NAME"
    ;;
  Linux)
    case "$ARCH_NAME" in
      x86_64|amd64|aarch64|arm64) info 'Linux (%s) is supported.\n' "$ARCH_NAME" ;;
      *) fail "Unsupported Linux architecture: $ARCH_NAME." ;;
    esac
    ;;
  *)
    fail "This script requires macOS or Linux. On Windows, run hornhoof.ps1."
    ;;
esac

stage "2 of 4  Verifying the kit"
[ -f "$MANIFEST" ] && [ ! -L "$MANIFEST" ] || fail "Missing or invalid manifest: $MANIFEST"
[ -f "$LAUNCHER" ] && [ ! -L "$LAUNCHER" ] || fail "Missing or invalid launcher: $LAUNCHER"
EXPECTED="$(read_launcher_sha)" || fail "Cannot read launcher_sha256 from manifest.json."
EXPECTED="$(printf '%s' "$EXPECTED" | tr 'A-F' 'a-f')"
case "$EXPECTED" in
  *[!0-9a-f]*|"") fail "Invalid launcher_sha256 in manifest.json." ;;
esac
[ "${#EXPECTED}" -eq 64 ] || fail "Invalid launcher checksum length."
ACTUAL="$(calc_sha256 "$LAUNCHER" 2>&1)" || fail "Cannot verify the launcher."
[ "$ACTUAL" = "$EXPECTED" ] || fail "Launcher checksum mismatch. Download the installer again."
[ -x "$LAUNCHER" ] || fail "The launcher is not executable: $LAUNCHER"
info 'Launcher checksum verified.\n'

# Commands that do not require a running Docker daemon can execute immediately.
case "${1-}" in
  install-command|doctor)
    stage "3 of 4  Running bootstrap tool"
    exec "$LAUNCHER" "$@"
    ;;
esac

stage "3 of 4  Checking Docker"
while :; do
  DOCKER_BIN="$(find_docker_bin || true)"
  if [ -n "$DOCKER_BIN" ]; then
    break
  fi
  print_docker_guide
  if [ "${HORNHOOF_RETRY_PROMPT:-auto}" = "off" ] || { [ "${HORNHOOF_RETRY_PROMPT:-auto}" = "auto" ] && [ ! -t 0 ]; }; then
    fail "Docker is not installed. Install Docker and run this installer again."
  fi
  printf '\nPress Enter to check Docker again, or type q to cancel: ' >&2
  if ! IFS= read -r reply; then
    fail "Docker check cancelled."
  fi
  case "$reply" in
    q|Q|quit|exit) fail "Docker check cancelled." ;;
  esac
done

# If DOCKER_HOST is unset and DOCKER_CONTEXT is set, verify its endpoint is a local Unix socket; clear remote contexts.
if [ -z "${DOCKER_HOST:-}" ] && [ -n "${DOCKER_CONTEXT:-}" ]; then
  CTX_HOST="$("$DOCKER_BIN" context inspect "$DOCKER_CONTEXT" --format '{{.Endpoints.docker.Host}}' 2>/dev/null || true)"
  case "$CTX_HOST" in
    unix:///*) ;;
    *) unset DOCKER_CONTEXT ;;
  esac
fi

DEADLINE=$(( $(now) + DOCKER_DEADLINE_SECONDS ))
OPENED=0
READY=0
LIMIT=10
while :; do
  LEFT=$(( DEADLINE - $(now) ))
  [ "$LEFT" -gt 0 ] || break
  if [ "$LEFT" -lt "$LIMIT" ]; then LIMIT="$LEFT"; fi
  docker_probe "$DOCKER_BIN" "$LIMIT"
  PROBE=$?
  if [ "$PROBE" -eq 0 ]; then READY=1; break; fi
  if [ "${1-}" = login ]; then
    fail "Sign-in needs a running instance. Start Docker and run open first."
  fi
  if [ "$PROBE" -eq 124 ]; then
    # A busy computer: the next question waits as long as there is time, and nothing is called missing.
    info 'Docker is slow to answer.\n'
    LIMIT="$DOCKER_DEADLINE_SECONDS"
  fi
  if [ "$OS_NAME" = "Darwin" ] && [ "$OPENED" -eq 0 ] && [ -d "$DOCKER_APP" ]; then
    info 'Starting Docker Desktop. Waiting up to %d seconds.\n' "$DOCKER_DEADLINE_SECONDS"
    /usr/bin/open -a "$DOCKER_APP" || fail "Cannot open Docker Desktop."
    OPENED=1
  else
    if [ "$OPENED" -eq 0 ] && [ "$PROBE" -ne 124 ]; then
      print_docker_guide
      OPENED=1
    fi
    LEFT=$(( DEADLINE - $(now) ))
    if [ "$LEFT" -gt 0 ]; then info 'Waiting for Docker. About %d seconds left.\n' "$LEFT"; fi
  fi
  LEFT=$(( DEADLINE - $(now) ))
  if [ "$LEFT" -gt 2 ]; then sleep 2; fi
done
[ "$READY" -eq 1 ] || fail "Docker did not become ready within $DOCKER_DEADLINE_SECONDS seconds.
  Start Docker and finish any first-run prompts, then run this installer again."
info 'Docker is ready.\n'

stage "4 of 4  Starting Hornhoof"
"$LAUNCHER" "$@"
CODE=$?
if [ "$CODE" -ne 0 ]; then
  printf '\nHornhoof exited with code %d. See the error above.\n' "$CODE" >&2
else
  info '\nDone.\n'
fi
exit "$CODE"
