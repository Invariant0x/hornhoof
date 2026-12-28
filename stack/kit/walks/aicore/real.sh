#!/bin/bash
# The core's program in place of the stand-in: `bash real.sh FOLDER SHA256 [OUT]`. FOLDER is compiled/aicore-<commit>
# with aicore-arm64. Checks the file, names it in program.json of a copy of HEAD, builds IMAGE and runs the
# walks: clients with ten idle minutes, beside them a joined computer, plain and with an owner of its own.
# `BASE`: an image already built of the same code. Only the program is laid over it, in seconds.
set -euo pipefail
folder=$(cd "$1" && pwd) sha=$2
out=${3:-$(mktemp -d)}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
echo "$sha  $folder/aicore-arm64" | shasum -a 256 -c -
mkdir -p "$out/src" "$out/program"
cp "$folder/aicore-arm64" "$out/program/aicore-arm64"
for file in LICENSE THIRD-PARTY.txt; do cp "$folder/$file" "$out/program/aicore-$file"; done
git -C "$root" archive HEAD | tar -x -C "$out/src"
commit=${folder##*/aicore-}
jq --arg v "$commit" --arg s "$sha" '.version=$v | .source=("aicore-" + $v) | .sha256.arm64=$s' "$out/src/src/external/inbox/program.json" > "$out/program.json"
cp "$out/program.json" "$out/src/src/external/inbox/program.json"
image=${IMAGE:-hornhoof-local/walk:real}
if [ -n "${BASE:-}" ]; then
  printf 'FROM %s\nCOPY --chmod=755 aicore-arm64 /app/dist/aicore\n' "$BASE" | docker build -q -t "$image" -f - "$out/program"
else
  CARGO_BUILD_JOBS=3
  sed "s/^ENV GGML_NATIVE=OFF\$/ENV GGML_NATIVE=OFF CARGO_BUILD_JOBS=$CARGO_BUILD_JOBS/" "$out/src/stack/docker/Dockerfile" > "$out/Dockerfile"
  # `LOCK`: a folder whoever builds on this machine holds.
  [ -z "${LOCK:-}" ] || until mkdir "$LOCK" 2>/dev/null; do sleep 10; done
  docker build -q --build-context "aicore=$out/program" -f "$out/Dockerfile" -t "$image" "$out/src" || { [ -z "${LOCK:-}" ] || rmdir "$LOCK"; exit 1; }
  [ -z "${LOCK:-}" ] || rmdir "$LOCK"
fi
[ -z "${BUILD_ONLY:-}" ] || exit 0
walks=$out/src/stack/kit/walks
bash "$walks/clients/walk.sh" "$image" "$out/clients" claude quiet > "$out/clients.log" 2>&1 &
clients=$!
bash "$walks/computer/walk.sh" "$image" "$out/computer" > "$out/computer.log" 2>&1 || echo "FAIL computer did not finish"
bash "$walks/computer/walk.sh" "$image" "$out/own" own > "$out/own.log" 2>&1 || echo "FAIL computer with an owner did not finish"
wait $clients || echo "FAIL clients did not finish"
for f in clients computer own; do
  echo "== $f: $(grep -c '^PASS' "$out/$f.log") passed, $(grep -c '^FAIL' "$out/$f.log") failed, $(grep -c '^SKIP' "$out/$f.log") skipped"
  grep '^FAIL\|^SKIP' "$out/$f.log" || true
done
echo "logs: $out"
