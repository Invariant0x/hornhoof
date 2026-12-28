#!/bin/bash
# One terminal command. The code is an argument of the local launcher only.
set -eu
# The release of the ship's version: it has the kits a ship does not carry. The number is written by the build.
release=https://github.com/Invariant0x/hornhoof/releases/download/v@VERSION@/hornhoof-@VERSION@
site=${1%/}
shift
case "$(uname -s)" in
  Darwin) os=macos ;;
  Linux) os=linux ;;
  *) echo "Use PowerShell on Windows." >&2; exit 1 ;;
esac
case "$(uname -m)" in
  arm64|aarch64) arch=arm64 ;;
  x86_64|amd64) arch=amd64 ;;
  *) echo "Unsupported CPU." >&2; exit 1 ;;
esac
# A shell under Rosetta calls an Apple Silicon Mac x86_64.
[ "$os-$(sysctl -n hw.optional.arm64 2>/dev/null || true)" != macos-1 ] || arch=arm64
kit=$(mktemp "${TMPDIR:-/tmp}/hornhoof.XXXXXXXX")
trap 'rm -f "$kit"' EXIT
echo "Hornhoof · Downloading the installer for ${os}-${arch}…" >&2
zip=""
# Silent: this small script may not be on the site, and GitHub is asked next without curl's error.
status=$(curl --proto '=https' -fs "$site/kits/${os}-${arch}/hornhoof.sh" -o "$kit" -w '%{http_code}') || {
  if [ "$status" != 404 ]; then
    echo "Hornhoof · Could not download the installer for ${os}-${arch}." >&2
    exit 1
  fi
  zip="$release-${os}-${arch}.zip"
  curl --proto '=https' --proto-redir '=https' -fSL --progress-bar "$release-${os}-${arch}.sh" -o "$kit" || {
    echo "Hornhoof · There is no kit for this system (${os}-${arch}) yet, or GitHub does not answer." >&2
    exit 1
  }
}
echo "Hornhoof · Checking whether the kit is installed…" >&2
# Keep this company's machine separate from an existing local project.
HORNHOOF_KIT_ORIGIN="$site" HORNHOOF_KIT_URL="$zip" HORNHOOF_INSTANCE="node-${3:0:16}" sh "$kit" "$@"
