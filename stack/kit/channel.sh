#!/bin/bash
# Publish the ZIP of one platform and its small online installer without rebuilding the kit.
# Usage: [KIT_PLATFORM=linux-arm64] bash stack/kit/channel.sh ZIP SHA256 CHANNEL
set -euo pipefail
[ "$#" -eq 3 ] || { echo "Usage: channel.sh ZIP SHA256 CHANNEL" >&2; exit 2; }
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
zip=$1
sha=$2
channel=$3
platform=${KIT_PLATFORM:-macos-arm64}
kit="$channel/kits/$platform"
instance=${KIT_DEFAULT_INSTANCE:-keel}
[[ "$instance" =~ ^[a-z][a-z0-9-]{0,31}$ && "$instance" != *--* && "$instance" != *- ]] ||
  { echo "Invalid default installation name." >&2; exit 1; }
mkdir -p "$kit"
work=$(mktemp -d "$kit/.publish.XXXXXX")
trap 'rm -rf "$work"' EXIT
cp "$zip" "$work/hornhoof.zip"
[ -s "$work/hornhoof.zip" ] && [ "$(shasum -a 256 < "$work/hornhoof.zip" | awk '{print $1}')" = "$sha" ] ||
  { echo "ZIP SHA-256 mismatch." >&2; exit 1; }
# Resolve the two content IDs from the exact Docker archive in this release.
version=$(sed -nE 's/^version = "([0-9]+\.[0-9]+\.[0-9]+)"$/\1/p' "$here/../../Cargo.toml")
top="HornhoofTrading-$version-$platform"
image="$top/image/hornhoof-trading-$version.tar.gz"
manifest=""
config=""
if unzip -Z1 "$zip" | grep -Fx "$image" >/dev/null; then
  manifest=$(unzip -p "$zip" "$top/manifest.json" | sed -nE 's/^[[:space:]]*"image_id"[[:space:]]*:[[:space:]]*"(sha256:[0-9a-f]{64})".*/\1/p')
  config=$(unzip -p "$zip" "$image" | tar -xzOf - manifest.json | sed -nE 's/.*"Config"[[:space:]]*:[[:space:]]*"(blobs\/sha256\/)?([0-9a-f]{64})(\.json)?".*/sha256:\2/p')
  [[ "$manifest" =~ ^sha256:[0-9a-f]{64}$ && "$config" =~ ^sha256:[0-9a-f]{64}$ ]] ||
    { echo "Invalid Docker archive identity." >&2; exit 1; }
fi
case "$platform" in
  windows-*) installer=hornhoof.ps1 ;;
  *) installer=hornhoof.sh ;;
esac
sed -e "s/@VERSION@/$version/g" -e "s/@SHA256@/$sha/g" -e "s/@ARCH@/${platform##*-}/g" -e "s/@INSTANCE@/$instance/g" -e 's/@PLATFORM@/'"$platform"'/g' \
  -e "s/@IMAGE_CONFIG@/$config/g" -e "s/@IMAGE_MANIFEST@/$manifest/g" \
  -e 's/@ARCHIVE@/hornhoof.zip/g' -e '/^@PAYLOAD@$/d' "$here/${installer/hornhoof/install}.in" > "$work/$installer"
[ "$installer" != hornhoof.sh ] || sh -n "$work/$installer"
chmod 755 "$work/$installer"
chmod 644 "$work/hornhoof.zip"
for line in install.sh install.ps1; do
  sed "s/@VERSION@/$version/g" "$here/$line" > "$work/$line" && mv -f "$work/$line" "$channel/$line"
done
# Replace via rename. Old channels may have a hard link to the offline installer.
mv -f "$work/hornhoof.zip" "$kit/hornhoof.zip"
mv -f "$work/$installer" "$kit/$installer"
