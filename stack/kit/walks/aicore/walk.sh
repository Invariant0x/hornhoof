#!/bin/bash
# The image takes `aicore` only as the manifest names it: bash walk.sh FOLDER, with the aicore-* files of a release.
# Builds the Dockerfile's stage `program` with them, with a spoilt file and with none.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
arch=$(docker version --format '{{.Server.Arch}}')

# $1: what is expected, $2: what the folder holds.
build() {
  local got=image
  docker build -q --target program --build-context "aicore=$work" -f "$root/stack/docker/Dockerfile" "$root" \
    > "$work.log" 2>&1 || got=refused
  if [ "$got" = "$1" ]; then echo "PASS $2: $got"; else echo "FAIL $2: $got"; tail -15 "$work.log"; rm -f "$work.log"; exit 1; fi
  rm -f "$work.log"
}

cp "${1:?The folder with the aicore-* files}"/aicore-* "$work/"
build image "the named file"
echo "# spoilt" >> "$work/aicore-$arch"
build refused "a spoilt file"
rm "$work/aicore-$arch"
build refused "no file"
