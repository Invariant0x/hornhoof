#!/usr/bin/env bash
# DOCKER scenario (№2372, scenario 9): stop only the stand's Docker Engine while a synthetic write runs, start it, and check
# what survived. Follows section 3 of the #2371 stand runbook; the stand's own variables come from $STAND_ENV (an env file
# the #2371 stand writes: MACHINE_ID ENGINE_ID DOCKER_ROOT SOCKET DOCKER_UNIT [SOCKET_UNIT] FIXTURE_MOUNT FIXTURE_SOURCE
# TENANT_A TENANT_B EVIDENCE PROBE IMAGE). Run from the repository root, after the driver has built the ROT world.
# Refuses to go on when the stand's identity checks do not hold. Nothing but the stand's Engine is stopped.
set -euo pipefail
: "${STAND_ENV:?STAND_ENV is required}"
# shellcheck disable=SC1090
source "$STAND_ENV"
: "${BENCH_EVIDENCE:?}" "${MACHINE_ID:?}" "${ENGINE_ID:?}" "${DOCKER_ROOT:?}" "${SOCKET:?}" "${DOCKER_UNIT:?}" "${FIXTURE_MOUNT:?}" "${FIXTURE_SOURCE:?}" "${TENANT_A:?}" "${EVIDENCE:?}" "${PROBE:?}" "${IMAGE:?}"
HERE=$(cd "$(dirname "$0")" && pwd)
log() { printf '%s %s\n' "$(date -u +%FT%TZ)" "$*"; }
docker_vm() { env -u DOCKER_HOST -u DOCKER_CONTEXT docker --host "unix://$SOCKET" "$@"; }
step_exit() { log "step=$1 exit=$2"; }

# 1. identity and inventory (runbook section 1, the checks that must hold before anything is stopped)
test "$(cat /etc/machine-id)" = "$MACHINE_ID"
test -S "$SOCKET"
test "$(findmnt -n -o SOURCE --mountpoint "$FIXTURE_MOUNT")" = "$FIXTURE_SOURCE"
test "$(findmnt -n -o SOURCE --target "$DOCKER_ROOT")" != "$FIXTURE_SOURCE"
test "$(docker_vm info --format '{{.ID}}')" = "$ENGINE_ID"
test "$(docker_vm info --format '{{.DockerRootDir}}')" = "$DOCKER_ROOT"
test "$(docker_vm info --format '{{.LiveRestoreEnabled}}')" = false
case "$IMAGE" in *@sha256:*) ;; *) echo "IMAGE must be pinned by digest" >&2; exit 1 ;; esac
test "$(docker_vm ps -q)" = ""
log "identity and inventory hold"

# 2. protected data and the accounts as they stand before the stop (the driver's world; KEEP phase "before-docker-stop")
BENCH_PHASE=before-docker-stop node_modules/.bin/tsx bench/driver/bench-2369.ts keep-verify
python3 "$PROBE" --layer docker_vm --scope guest-fixture-filesystem measure "$FIXTURE_MOUNT" --mount "$FIXTURE_MOUNT" > "$EVIDENCE/vm-before.jsonl"

# 3. a synthetic write in a container, confirmed running and unfinished before the stop (runbook section 3)
RUN_ID=probe-restart
CONTAINER=hh2371-write-probe
cid=$(docker_vm run -d --name "$CONTAINER" --label org.hornhoof.task=2371 \
  --network none --restart=no --pull=never --read-only \
  --user "$(id -u):$(id -g)" --cap-drop=ALL --security-opt no-new-privileges \
  --mount "type=bind,src=$TENANT_A,dst=/fixture" \
  --mount "type=bind,src=$PROBE,dst=/probe.py,readonly" \
  --entrypoint python3 "$IMAGE" /probe.py --layer docker_vm \
  --scope tenant:test-a write /fixture "$RUN_ID" --chunks 120 --interval 1)
test -n "$cid"
for attempt in {1..30}; do
  docker_vm logs "$cid" > "$EVIDENCE/writer-before.jsonl" 2>&1
  if python3 -c 'import json,sys; rows=[json.loads(x) for x in sys.stdin]; sys.exit(not any(x["status"]=="writing" for x in rows) or any(x["status"]=="complete" for x in rows))' < "$EVIDENCE/writer-before.jsonl"; then break; fi
  sleep 1
done
python3 -c 'import json,sys; rows=[json.loads(x) for x in sys.stdin]; assert any(x["status"]=="writing" for x in rows) and not any(x["status"]=="complete" for x in rows)' < "$EVIDENCE/writer-before.jsonl"
sha256sum "$TENANT_A/$RUN_ID/checkpoint.bin" > "$EVIDENCE/checkpoint.sha256"
test "$(docker_vm ps -q --no-trunc)" = "$cid"
test "$(docker_vm info --format '{{.ID}}')" = "$ENGINE_ID"

# 4. stop only the stand's units, and always start them again (the trap)
units=("$DOCKER_UNIT")
if [[ -n ${SOCKET_UNIT:-} ]]; then units+=("$SOCKET_UNIT"); fi
restore_on_error() { previous_exit=$?; trap - EXIT; sudo systemctl start "${units[@]}" || printf 'Automatic restart failed\n' >&2; exit "$previous_exit"; }
trap restore_on_error EXIT
log "stopping: ${units[*]}"
set +e; sudo systemctl stop "${units[@]}"; stop_exit=$?; set -e
step_exit stop "$stop_exit"
for unit in "${units[@]}"; do if systemctl is-active --quiet "$unit"; then printf 'Still active: %s\n' "$unit"; exit 1; fi; done
# the host's own measure while the Engine is away: the VM is marked unavailable, the host row is taken here
python3 "$PROBE" --layer host --scope host-reserve measure "$FIXTURE_MOUNT" --mount "$FIXTURE_MOUNT" > "$EVIDENCE/host-at-stop.jsonl" || true
python3 "$PROBE" --layer docker_vm --scope guest-fixture-filesystem host-unavailable --reason 'Docker Engine stopped on purpose' > "$EVIDENCE/vm-at-stop.jsonl" || true
log "stopped"
set +e; sudo systemctl start "${units[@]}"; start_exit=$?; set -e
step_exit start "$start_exit"
for unit in "${units[@]}"; do systemctl is-active "$unit"; done
trap - EXIT
for attempt in {1..30}; do docker_vm info >/dev/null 2>&1 && break; sleep 1; done
test "$(docker_vm info --format '{{.ID}}')" = "$ENGINE_ID"
test "$(docker_vm info --format '{{.DockerRootDir}}')" = "$DOCKER_ROOT"
log "ready after start"
docker_vm inspect --format '{{.State.Status}} {{.State.ExitCode}} {{.State.FinishedAt}}' "$cid" > "$EVIDENCE/writer-after-state.txt"
docker_vm logs "$cid" > "$EVIDENCE/writer-after.jsonl" 2>&1 || true
sha256sum -c "$EVIDENCE/checkpoint.sha256"
python3 "$PROBE" --layer docker_vm --scope tenant:test-a verify "$TENANT_A/$RUN_ID" --chunks 120 --require-partial > "$EVIDENCE/interrupted-write.jsonl"
python3 "$PROBE" --layer docker_vm --scope guest-fixture-filesystem measure "$FIXTURE_MOUNT" --mount "$FIXTURE_MOUNT" > "$EVIDENCE/vm-after-restart.jsonl"

# 5. the same write again on the restored Engine, ending whole; then the protected data and the accounts once more
cid_after=$(docker_vm run -d --name hh2371-write-after --label org.hornhoof.task=2371 --network none --restart=no --pull=never --read-only \
  --user "$(id -u):$(id -g)" --cap-drop=ALL --security-opt no-new-privileges \
  --mount "type=bind,src=$TENANT_A,dst=/fixture" --mount "type=bind,src=$PROBE,dst=/probe.py,readonly" \
  --entrypoint python3 "$IMAGE" /probe.py --layer docker_vm --scope tenant:test-a write /fixture probe-after-restart)
docker_vm wait "$cid_after" > "$EVIDENCE/recovery-exit.txt"
test "$(cat "$EVIDENCE/recovery-exit.txt")" = 0
python3 "$PROBE" --layer docker_vm --scope tenant:test-a verify "$TENANT_A/probe-after-restart" > "$EVIDENCE/recovery-verify.jsonl"
python3 -c 'import json,sys; assert json.load(sys.stdin)["status"] == "verified_complete"' < "$EVIDENCE/recovery-verify.jsonl"
BENCH_PHASE=after-docker-restart node_modules/.bin/tsx bench/driver/bench-2369.ts keep-verify
docker_vm rm -f "$CONTAINER" hh2371-write-after >/dev/null 2>&1 || true
log "docker-stop done: stop_exit=$stop_exit start_exit=$start_exit"
