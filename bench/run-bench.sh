#!/usr/bin/env bash
# №2372 / №2369: runs the synthetic scenarios of the disk budget on a disposable GitHub-hosted ubuntu-latest VM.
# Run from the root of a checkout of branch bench/2369 (the candidate's tree plus bench/ and .github/). Synthetic data only.
# Inputs (env):  CANDIDATE_SHA (40 hex; default bench/candidate.sha, else HEAD^), LOOP_BYTES (default 8 GiB), WORK (default /mnt/bench), STAND_ID (optional),
#                SCENARIOS (default all), STAND_ENV (optional: the #2371 stand's env file; then docker-stop.sh runs too).
# Output:        $WORK/evidence/  receipts.jsonl, run-info.txt, raw/*.log, SHA256SUMS ; tarball $WORK/evidence-<sha12>.tar.gz
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git rev-parse --show-toplevel)
# The candidate: CANDIDATE_SHA from the environment, else bench/candidate.sha (written by the Orchestrator), else HEAD^ of the branch.
if [[ -z "${CANDIDATE_SHA:-}" ]]; then
  if [[ -s "$HERE/candidate.sha" ]]; then CANDIDATE_SHA=$(tr -d '[:space:]' < "$HERE/candidate.sha"); else CANDIDATE_SHA=$(git -C "$REPO" rev-parse HEAD^); fi
fi
[[ "$CANDIDATE_SHA" =~ ^[0-9a-f]{40}$ ]] || { echo "REFUSED: the candidate is not a 40-character SHA" >&2; exit 2; }
export CANDIDATE_SHA
LOOP_BYTES=${LOOP_BYTES:-8589934592}
WORK=${WORK:-/mnt/bench}
SCENARIOS=${SCENARIOS:-all}
EV="$WORK/evidence"
MNT="$WORK/fs"
IMG="$WORK/fixtures.img"
utc() { date -u +%FT%TZ; }
sudo mkdir -p "$WORK" && sudo chown "$(id -u):$(id -g)" "$WORK"
mkdir -p "$EV/raw" "$MNT"
exec > >(tee -a "$EV/raw/run-bench.log") 2>&1

head_sha=$(git -C "$REPO" rev-parse HEAD)
base_ok=no
git -C "$REPO" merge-base --is-ancestor "$CANDIDATE_SHA" HEAD 2>/dev/null && base_ok=yes
{
  echo "utc_start=$(utc)"
  echo "candidate_sha=$CANDIDATE_SHA"
  echo "checkout_head=$head_sha"
  echo "candidate_is_ancestor_of_head=$base_ok"
  echo "candidate_tree_diff_names (excluding bench/ and .github/):"
  git -C "$REPO" diff --name-only "$CANDIDATE_SHA" HEAD -- . ':!bench' ':!.github' 2>/dev/null || echo "(candidate not in this clone)"
  echo "git_status_porcelain:"; git -C "$REPO" status --porcelain=v1 | head -50
  echo "os=$(. /etc/os-release && echo "$PRETTY_NAME")"; echo "kernel=$(uname -r)"; echo "node=$(node -v)"; echo "npm=$(npm -v)"
  echo "docker=$(docker --version 2>/dev/null || echo none)"
  echo "loop_bytes=$LOOP_BYTES"
} | tee "$EV/run-info.txt"
# The candidate's own files must be those of the SHA: nothing but bench/ may differ.
if [[ "$base_ok" != yes ]] || [[ -n "$(git -C "$REPO" diff --name-only "$CANDIDATE_SHA" HEAD -- . ':!bench' ':!.github')" ]]; then
  echo "REFUSED: the checkout is not the candidate SHA plus bench/ and .github/ only" >&2; exit 2
fi

cleanup() {
  set +e
  mountpoint -q "$MNT" && sudo umount "$MNT"
  [[ -n "${LOOP:-}" ]] && sudo losetup -d "$LOOP"
  rm -f "$IMG"
}
trap cleanup EXIT

cd "$REPO"
echo "== install ($(utc))"
npm ci --no-audit --no-fund 2>&1 | tail -3
npm run build -w packages/protocol 2>&1 | tail -3
npm i --no-save --no-audit --no-fund tsx@4 2>&1 | tail -2

echo "== bounded filesystem ($(utc))"
# A real file of the stated size (allocated, not sparse), a loop device, ext4 with no reserved blocks.
sudo fallocate -l "$LOOP_BYTES" "$IMG"
LOOP=$(sudo losetup -f --show "$IMG")
sudo mkfs.ext4 -q -m 0 "$LOOP"
sudo mount "$LOOP" "$MNT"
sudo chown "$(id -u):$(id -g)" "$MNT"
findmnt -n -o SOURCE,TARGET,FSTYPE,SIZE "$MNT" | tee "$EV/raw/fixtures-mount.txt"
df -B1 -P "$MNT" | tee "$EV/raw/fixtures-df-before.txt"
mkdir -p "$MNT/fixtures"

export BENCH_ROOT="$MNT/fixtures" BENCH_EVIDENCE="$EV" BENCH_BOUNDED=1 CANDIDATE_SHA STAND_ID="${STAND_ID:-}"
[[ -z "$STAND_ID" ]] && unset STAND_ID
export BENCH_RUN_ID="run-$(date -u +%Y%m%dT%H%M%S)"
echo "== scenarios: $SCENARIOS ($(utc))"
set +e
node_modules/.bin/tsx bench/driver/bench-2369.ts "$SCENARIOS" 2>&1 | tee "$EV/raw/driver.log"
driver_exit=${PIPESTATUS[0]}
set -e
echo "driver_exit=$driver_exit" | tee -a "$EV/run-info.txt"

if [[ -n "${STAND_ENV:-}" && -f "${STAND_ENV}" ]]; then
  echo "== docker stop on the stand ($(utc))"
  set +e
  BENCH_EVIDENCE="$EV" bash "$HERE/docker-stop.sh" 2>&1 | tee "$EV/raw/docker-stop.log"
  echo "docker_stop_exit=${PIPESTATUS[0]}" | tee -a "$EV/run-info.txt"
  set -e
else
  echo "docker-stop: not run (no STAND_ENV from the #2371 stand); DOCKER stays OPEN" | tee -a "$EV/run-info.txt"
fi

df -B1 -P "$MNT" | tee "$EV/raw/fixtures-df-after.txt"
echo "utc_end=$(utc)" | tee -a "$EV/run-info.txt"
bash "$HERE/scrub-check.sh" "$EV"
( cd "$EV" && find . -type f ! -name SHA256SUMS -print0 | sort -z | xargs -0 sha256sum > SHA256SUMS )
tar -C "$WORK" -czf "$WORK/evidence-${CANDIDATE_SHA:0:12}.tar.gz" evidence
ls -l "$WORK/evidence-${CANDIDATE_SHA:0:12}.tar.gz"
exit "$driver_exit"
