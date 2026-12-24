#!/bin/sh
# The scenario of the canon-check kit on a machine with Docker. Run from the root of the repository: sh stack/docker/canon-check/run.sh
# NOT VERIFIED HERE: the machine this was written on has no Docker. The logic is rehearsed by `node stack/docker/canon-check/local.mjs`.
set -eu
KIT=stack/docker/canon-check
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
docker build -q -f "$KIT/Dockerfile.executor" -t canon-check-executor .
docker build -q -f "$KIT/Dockerfile.checker" -t canon-check-checker .
# What the system gave the project as its pin: version and release_id of the release built into the checker image.
PIN="$(docker run --rm --network none canon-check-checker sh -c 'cat /system-approved/canon/releases/*/release.json' | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{const m=JSON.parse(s);console.log(m.version+" "+m.release_id)})')"
VERSION="${PIN% *}"; RELEASE_ID="${PIN#* }"
chmod 777 "$WORK"
echo "== executor: makes the variants, sees only /work =="
docker run --rm --network none --read-only --tmpfs /tmp --cap-drop ALL --security-opt no-new-privileges \
  -v "$WORK:/work" -e VERSION="$VERSION" -e RELEASE_ID="$RELEASE_ID" canon-check-executor
echo "== checker: the variants read-only, the systems its own =="
docker run --rm --network none --read-only --tmpfs /tmp --cap-drop ALL --security-opt no-new-privileges \
  --tmpfs /system-approved/evidence:uid=1000 --tmpfs /system-unapproved/evidence:uid=1000 \
  -v "$WORK:/work:ro" canon-check-checker
