#!/bin/bash
# The folder an image build takes `aicore` from, filled with the stand-in, for checks only: bash folder.sh DIR
# In a GitHub job it also names the folder to build-kit.sh, and the stand-in in the manifest of that checkout.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1"
for arch in arm64 amd64; do cp "$here/stand-in.py" "$1/aicore-$arch"; done
echo "The stand-in" | tee "$1/aicore-LICENSE" > "$1/aicore-THIRD-PARTY.txt"
[ -n "${GITHUB_ENV-}" ] || exit 0
echo "AICORE_DIR=$1" >> "$GITHUB_ENV"
manifest=$here/../../../../src/external/inbox/program.json
named=$(jq --arg s "$(sha256sum "$here/stand-in.py" | cut -c1-64)" '.sha256 = {arm64: $s, amd64: $s}' "$manifest")
echo "$named" > "$manifest"
