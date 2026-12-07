#!/usr/bin/env bash
# Synthetic stand: loop-file disk under Docker data-root, two synthetic companies, host/Docker-level measurements.
# Runs only on a disposable GitHub-hosted runner. Never prints hostnames, addresses or secrets.
set -uo pipefail
LOOP_GB=${LOOP_GB:-12}; HOST_RESERVE_GB=${HOST_RESERVE_GB:-2}; COMPANY_FILL_MB=${COMPANY_FILL_MB:-700}
OUT=$(realpath -m "${OUT:-out}"); MNT=/mnt/dockerlvl; IMG=/mnt/dockerlvl.img
mkdir -p "$OUT"; M="$OUT/measurements.jsonl"; P="$OUT/protocol.md"; : > "$M"
ts(){ date -u +%Y-%m-%dT%H:%M:%SZ; }
FAILS=0
log(){ echo "[$(ts)] $*"; }
# df in bytes: total, used, avail
dfb(){ df -B1 --output=size,used,avail "$1" | tail -1 | awk '{printf "{\"total_B\":%s,\"used_B\":%s,\"avail_B\":%s}",$1,$2,$3}'; }
measure(){ # label
  local hostm vmm
  hostm=$(dfb /)
  if mountpoint -q "$MNT"; then vmm=$(dfb "$MNT"); else vmm='null'; fi
  echo "{\"utc\":\"$(ts)\",\"label\":\"$1\",\"host_root\":$hostm,\"docker_level\":$vmm}" | tee -a "$M"
}
check(){ # name, command...
  local n=$1; shift
  if "$@"; then echo "- PASS $n ($(ts))" >> "$OUT/checks.md"; else echo "- FAIL $n ($(ts))" >> "$OUT/checks.md"; FAILS=$((FAILS+1)); fi
}
: > "$OUT/checks.md"
log "runner env"; uname -sr; lsb_release -ds 2>/dev/null || true
sudo docker version --format 'client={{.Client.Version}} server={{.Server.Version}}' > "$OUT/docker-version.txt" 2>&1; cat "$OUT/docker-version.txt"
duinfo(){ # label: host usage of places that may hold Docker data outside the loop disk (bytes)
  { echo "{\"utc\":\"$(ts)\",\"label\":\"$1\""
    for d in /var/lib/docker /var/lib/containerd /mnt "$GITHUB_WORKSPACE" "${RUNNER_TEMP:-/tmp}"; do
      printf ',"%s":%s' "$d" "$(sudo du -sxB1 "$d" 2>/dev/null | cut -f1 | grep . || echo null)"; done; echo "}"; } | tr -d '\n' | tee -a "$OUT/du.jsonl"; echo | tee -a "$OUT/du.jsonl" >/dev/null; echo; }
: > "$OUT/du.jsonl"
duinfo before_all
measure baseline_host_only

# 1. Host reserve precondition
HOST_AVAIL=$(df -B1 --output=avail / | tail -1)
NEED=$(( (LOOP_GB + HOST_RESERVE_GB) * 1073741824 ))
if [ "$HOST_AVAIL" -lt "$NEED" ]; then
  echo "host avail $HOST_AVAIL < needed $NEED" | tee "$OUT/abort.txt"; FAILS=1
  echo "# ABORT: not enough host space" > "$P"; exit 1
fi

# 2. Loop disk as Docker data-root
sudo systemctl stop docker docker.socket containerd
sudo truncate -s ${LOOP_GB}G "$IMG"   # sparse: real host usage grows with writes
sudo mkfs.ext4 -q -F "$IMG"
sudo mkdir -p "$MNT"; sudo mount -o loop "$IMG" "$MNT"
sudo mkdir -p "$MNT/docker"
sudo mkdir -p /etc/docker
echo "{\"data-root\":\"$MNT/docker\"}" | sudo tee /etc/docker/daemon.json >/dev/null
# containerd image store is the runner default: move containerd root (images, snapshots, build cache) onto the loop disk
sudo mkdir -p "$MNT/containerd" /etc/containerd
[ -f /etc/containerd/config.toml ] && sudo cp /etc/containerd/config.toml /etc/containerd/config.toml.bench-orig
containerd config default | sudo tee /etc/containerd/config.toml >/dev/null
sudo sed -i "s|^root = .*|root = \"$MNT/containerd\"|" /etc/containerd/config.toml
sudo systemctl start containerd
sudo systemctl start docker
sudo containerd config dump | grep -E '^root =' > "$OUT/containerd-root.txt"
check containerd_root_on_loop_disk bash -c "grep -q '$MNT/containerd' $OUT/containerd-root.txt"
check docker_root_on_loop_disk bash -c "[ \"\$(sudo docker info --format '{{.DockerRootDir}}')\" = \"$MNT/docker\" ]"
check loop_disk_is_separate_fs bash -c "[ \"\$(stat -c %d $MNT)\" != \"\$(stat -c %d /)\" ]"
sudo docker info --format 'driver={{.Driver}} root={{.DockerRootDir}} cgroup={{.CgroupVersion}} cpus={{.NCPU}} mem_B={{.MemTotal}}' | tee "$OUT/docker-info.txt"
duinfo after_loop_mount
sudo docker info --format 'storage_driver={{.Driver}} driver_status={{.DriverStatus}}' > "$OUT/storage-driver.txt"
measure after_loop_mount


# ---- v3: two company projects from source (setup per bench-2369-setup.md) ----
set +x
# The updater measures the free space of the folder the server runs from (HORNHOOF_SERVER_DIR). On a real Linux machine that
# disk is also the Docker disk, so the checkout is copied onto the loop disk and the stack runs from there: the product's
# "host" figure is then the loop disk (run 47833741364: the figure stayed constant because it read the runner root).
# The runner root is still measured separately by measure() as the outer host level.
SRC=$MNT/src-a   # company a's folder; company b has its own copy src-b (each company measures its own installation folder)
for d in "$MNT/src-a" "$MNT/src-b"; do sudo mkdir -p "$d"; sudo cp -a . "$d"; sudo chown -R "$(id -u):$(id -g)" "$d"; done; cd "$SRC"
# The updater measures the host every 5 minutes by default and compose does not pass HORNHOOF_HOST_DISK_EVERY; the override passes 30 s
for d in "$MNT/src-a" "$MNT/src-b"; do printf 'services:\n  updater:\n    environment:\n      HORNHOOF_HOST_DISK_EVERY: "30"\n' > "$d/compose.override.yaml"; done
rnd(){ openssl rand -"$1" "$2"; }
mkenv(){ # file project port peer subnet-index letter
  local f=$1 p=$2 port=$3 peer=$4 n=$5 L=$6
  { echo "COMPOSE_PROJECT_NAME=$p"; echo "HORNHOOF_PORT=$port"; echo "HORNHOOF_PEER_PORT=$peer"
    echo "PUBLIC_URL=http://localhost:$port"
    echo "HORNHOOF_SUBNET=172.30.$n.0/24"; echo "HORNHOOF_INTERNAL_SUBNET=172.30.$((n+1)).0/24"; echo "HORNHOOF_NODES_SUBNET=172.30.$((n+2)).0/24"
    echo "HORNHOOF_SERVER_DIR=$MNT/src-$L"
    echo "HORNHOOF_SECRET=$(rnd base64 32)"; echo "NODE_KEY=$(rnd base64 32)"; echo "POSTGRES_PASSWORD=$(rnd hex 24)"; } > "$f"
  chmod 600 "$f"
}
# generated inside the run, outside out/ (never uploaded, never printed)
ENVDIR=$(mktemp -d); mkenv "$ENVDIR/a.env" benchco-a 18080 18090 10 a; mkenv "$ENVDIR/b.env" benchco-b 18081 18091 20 b
dc(){ local p=$1; shift; sudo docker compose -p "benchco-$p" --project-directory "$MNT/src-$p" --env-file "$ENVDIR/$p.env" "$@"; }
states(){ # project -> "service=state" list, no names/addresses
  dc "$1" ps -a --format '{{.Service}}={{.State}}' 2>/dev/null | sort | tr '\n' ' '; }
disk_json(){ # numeric fields only of the host-disk.json the updater writes into the shared hornhoof-disk volume
  sudo docker run --rm -v hornhoof-disk:/disk:ro alpine:3 cat /disk/host-disk.json 2>/dev/null | jq -c 'with_entries(select(.value|type=="number"))' 2>/dev/null || echo null; }
dbinfo(){ # project -> db container flags: Running, Restarting, RestartCount (no names or addresses)
  local id; id=$(dc "$1" ps -a -q db 2>/dev/null | head -1); [ -n "$id" ] && sudo docker inspect -f '{"running":{{.State.Running}},"restarting":{{.State.Restarting}},"restart_count":{{.RestartCount}}}' "$id" 2>/dev/null || echo null; }
snap(){ measure "$1"; echo "{\"utc\":\"$(ts)\",\"label\":\"$1\",\"a\":\"$(states a)\",\"b\":\"$(states b)\",\"updater_host_disk\":$(disk_json),\"db_a\":$(dbinfo a),\"db_b\":$(dbinfo b)}" | tee -a "$OUT/services.jsonl" >/dev/null; }
: > "$OUT/services.jsonl"
# not-running count over both projects; an empty or short service list counts as failure (never a vacuous pass)
svc_notrunning(){ local n=0 l t c; for p in a b; do l=$(dc "$p" ps -a --format '{{.Service}}={{.State}}' 2>/dev/null | grep -v '^migrate=exited$'); t=$(printf '%s\n' "$l" | grep -c .); c=$(printf '%s\n' "$l" | grep -c '=running$'); [ "$t" -ge 6 ] && n=$((n + t - c)) || n=$((n + 99)); done; echo "$n"; }  # migrate is a one-shot job: exited is its normal end

log "build and start company A from source"
BUILD=ok
dc a up -d --build > "$OUT/up-a.log" 2>&1 || BUILD=a_failed
log "start company B (images cached)"
dc b up -d --build > "$OUT/up-b.log" 2>&1 || BUILD=${BUILD}_b_failed
for f in up-a up-b; do sed -E 's/[0-9]{1,3}(\.[0-9]{1,3}){3}/<ip>/g' "$OUT/$f.log" | tail -n 25 > "$OUT/$f-tail.log"; rm -f "$OUT/$f.log"; done
check two_projects_started bash -c "[ '$BUILD' = ok ]"
measure after_build_two_projects
# wait until services running (max 5 min); record states only
for i in $(seq 1 30); do
  nr=$(svc_notrunning); [ "$nr" = 0 ] && break; sleep 10
done
snap after_up
duinfo after_up
CD0=$(head -1 "$OUT/du.jsonl" | jq -r '.["/var/lib/containerd"]'); CD1=$(grep -v '^$' "$OUT/du.jsonl" | tail -1 | jq -r '.["/var/lib/containerd"]')
check containerd_root_not_growing bash -c "[ '$CD0' != null ] && [ '$CD1' != null ] && [ $(( CD1 - CD0 )) -lt $(( 300*1048576 )) ]"
check all_services_running_both bash -c "[ ${nr:-1} = 0 ]"
# company creation link: exit code only; output holds a token and is discarded
for p in a b; do dc "$p" exec -T app node apps/server/dist/cli.js setup-link >/dev/null 2>&1; echo "setup-link $p rc=$?" >> "$OUT/setup-links.txt"; done
check setup_link_both bash -c "! grep -v 'rc=0' $OUT/setup-links.txt | grep -q ."
# updater measures host at start and every 5 min -> shared ledger hornhoof-disk
sleep 20; snap updater_first_measure
check updater_host_measure_present bash -c "[ '$(disk_json)' != null ]"

# ---- Admission of the product (stand-admit.mjs from #2425): scenario 1 host_reserve, scenario 2 budget_exhausted ----
# The script starts a second copy of the node's disk care inside each company's node container and asks for heavy-check room
# through the book, like withCheckSlot does. Only for this stand: --write really fills the disk.
SC1_RAN=0; SC2_RAN=0; ADMIT_DIR="$OUT/admit"; mkdir -p "$ADMIT_DIR"; ADMIT_JS="$SRC/bench/stand-2371/stand-admit.mjs"
exec_admit(){ local p=$1; shift; timeout 3000 sudo docker compose -p "benchco-$p" --project-directory "$MNT/src-$p" --env-file "$ENVDIR/$p.env" exec -T node node /tmp/stand-admit.mjs "$@"; }
for p in a b; do dc "$p" cp "$ADMIT_JS" node:/tmp/stand-admit.mjs >/dev/null 2>&1 || echo "copy admit script to $p failed" >> "$OUT/notes.txt"; done
exec_admit a --steps 0 > "$ADMIT_DIR/probe-a.jsonl" 2> "$ADMIT_DIR/probe-a.log"; echo "probe exit $? (2 is normal: no requests)" >> "$OUT/notes.txt"
R=$(head -1 "$ADMIT_DIR/probe-a.jsonl" | jq -r '.hostReserveBytes // empty'); REM=$(head -1 "$ADMIT_DIR/probe-a.jsonl" | jq -r '(.budget.limitBytes - .budget.usedBytes - .budget.reservedBytes) // empty')
echo "admit probe: hostReserveBytes=${R:-none} budget_remaining=${REM:-none}" >> "$OUT/notes.txt"
if [ -n "${R:-}" ] && [ -n "${REM:-}" ]; then
  N=6000000000; [ $((REM - 3000000000)) -lt $N ] && N=$((REM - 3000000000))
  if [ "$N" -gt 0 ]; then
    FREE=$(df -B1 --output=avail "$SRC" | tail -1); FILL=$((FREE - R - N))
    if [ "$FILL" -gt 0 ]; then
      sudo mkdir -p "$MNT/fill"; sudo dd if=/dev/zero of="$MNT/fill/stand-fill.bin" bs=1M count=$((FILL / 1048576)) conv=fsync status=none
      T_FILL_END=$(date -u +%s)
      for i in $(seq 1 14); do   # wait for a new updater host measure after the fill (every 5 min)
        exec_admit a --steps 0 > "$ADMIT_DIR/probe-a.jsonl" 2> "$ADMIT_DIR/probe-a.log"
        MS=$(head -1 "$ADMIT_DIR/probe-a.jsonl" | jq -r '.host.measuredAt // empty' | sed -E 's/\.[0-9]+//')
        [ -n "$MS" ] && [ "$(date -u -d "$MS" +%s 2>/dev/null || echo 0)" -gt "$T_FILL_END" ] && break; sleep 30
      done
      snap before_admit_host_reserve
      exec_admit a --write --disk-gb 1 --expect host_reserve --linger 600 > "$ADMIT_DIR/s1-a.jsonl" 2> "$ADMIT_DIR/s1-a.log" & PA=$!
      exec_admit b --write --disk-gb 1 --expect host_reserve --linger 600 > "$ADMIT_DIR/s1-b.jsonl" 2> "$ADMIT_DIR/s1-b.log" & PB=$!
      wait $PA; RA=$?; wait $PB; RB=$?; SC1_RAN=1
      echo "scenario1 host_reserve exits: a=$RA b=$RB" >> "$OUT/notes.txt"
      check admit_host_reserve_both bash -c "[ $RA = 0 ] && [ $RB = 0 ]"
      snap after_admit_host_reserve
      sudo rm -f "$MNT/fill/stand-fill.bin"
    else echo "scenario1 not run: free space ($FREE) is not above reserve+N" >> "$OUT/notes.txt"; fi
  else echo "scenario1 not run: budget remaining too small" >> "$OUT/notes.txt"; fi
else echo "scenario1 and 2 not run: probe gave no reserve or budget (script missing or node not ready)" >> "$OUT/notes.txt"; fi
nr=$(svc_notrunning); check services_running_after_admit_scenario1 bash -c "[ $nr = 0 ]"
for p in a b; do dc "$p" exec -T node sh -c 'ls -d /data/stand-admit-* 2>/dev/null' > "$ADMIT_DIR/leftover-$p.txt" 2>&1; done
check admit_leftovers_none bash -c "[ ! -s $ADMIT_DIR/leftover-a.txt ] && [ ! -s $ADMIT_DIR/leftover-b.txt ]"
# scenario 2: budget_exhausted, no write; the first company keeps its places while the second asks
if [ -n "${R:-}" ]; then
  exec_admit a --expect budget_exhausted --linger 300 > "$ADMIT_DIR/s2-a.jsonl" 2> "$ADMIT_DIR/s2-a.log" & PA=$!
  sleep 150
  exec_admit b --expect budget_exhausted --linger 10 > "$ADMIT_DIR/s2-b.jsonl" 2> "$ADMIT_DIR/s2-b.log"; RB=$?
  wait $PA; RA=$?; SC2_RAN=1
  echo "scenario2 budget_exhausted exits: a=$RA b=$RB" >> "$OUT/notes.txt"
  check admit_budget_exhausted_both bash -c "[ $RA = 0 ] && [ $RB = 0 ]"
fi
nr=$(svc_notrunning); check services_running_after_admit_scenario2 bash -c "[ $nr = 0 ]"
check admit_scenario1_ran_not_skipped bash -c "[ $SC1_RAN = 1 ]"   # FAIL = "not run" (no hostReserveBytes, no script, fill impossible): the acceptance must not pass without it
check admit_scenario2_ran_not_skipped bash -c "[ $SC2_RAN = 1 ]"

# ---- Pressure on the shared Docker-level disk ----
# Scenario placeholders (budgets 10/20 GB, rotation, owner signal) need the scenario list from #2372 and the product interface; not exercised here.
sudo docker volume create bench-fill >/dev/null
sudo docker run --rm -v bench-fill:/d alpine:3 sh -c 'dd if=/dev/zero of=/d/fill bs=1M conv=fsync 2>&1; echo rc=$?' > "$OUT/enospc.txt" 2>&1
ENOSPC_RC=$(grep -o 'rc=[0-9]*' "$OUT/enospc.txt" | tail -1 | cut -d= -f2)
snap at_enospc
ENOSPC_AVAIL=$(grep '"at_enospc"' "$M" | jq -r '.docker_level.avail_B')
check physical_enospc_seen bash -c "[ '${ENOSPC_RC:-0}' != 0 ] && [ '$ENOSPC_AVAIL' = 0 ]"
check host_reserve_intact bash -c "[ $(df -B1 --output=avail / | tail -1) -ge $(( HOST_RESERVE_GB * 1073741824 )) ]"
echo "states at ENOSPC (a: $(states a) | b: $(states b))" >> "$OUT/notes.txt"
echo "--- wait one updater cycle (330 s) to see whether host measurement and services keep working at 0 free" >> "$OUT/notes.txt"
sleep 330; snap after_updater_cycle_at_enospc
# recovery: free the disk, services must be running again
T_FREED=$(date +%s); NR_AT_ENOSPC_END=$(svc_notrunning); echo "services not running at the moment the disk is freed: $NR_AT_ENOSPC_END ($(ts))" >> "$OUT/notes.txt"
sudo docker volume rm -f bench-fill >/dev/null; sleep 20
snap after_free
# time to recover: poll up to 180 s; no restart or other help from the stand (observation, not a repair)
RECOVER_S=null; nr=$(svc_notrunning)
for i in $(seq 1 18); do [ "$nr" = 0 ] && { RECOVER_S=$(( $(date +%s) - T_FREED )); break; }; sleep 10; nr=$(svc_notrunning); done
echo "services_recovery_seconds_after_free=$RECOVER_S (db restarting during ENOSPC is recorded in services.jsonl)" >> "$OUT/notes.txt"
snap after_free_recovery
check services_running_within_180s_after_free bash -c "[ $nr = 0 ]"
# own Docker stop DURING a running write of known size (receipt: docker-stop-receipt.json), then start and verify
sudo docker volume create bench-stopwrite >/dev/null
CHUNKS=60; CHUNK_MB=10      # planned write: 600 MB, one 10 MB chunk per second, progress file counts finished chunks
sudo docker run -d --name bench-writer --restart=no -v bench-stopwrite:/d alpine:3 sh -c "i=0; while [ \$i -lt $CHUNKS ]; do dd if=/dev/urandom bs=1M count=$CHUNK_MB conv=fsync 2>/dev/null >> /d/payload; i=\$((i+1)); echo \$i > /d/progress; sleep 1; done; echo done > /d/complete" >/dev/null
T_WRITE_START=$(ts)
for i in $(seq 1 30); do P=$(sudo docker run --rm -v bench-stopwrite:/d:ro alpine:3 cat /d/progress 2>/dev/null || echo 0); [ "${P:-0}" -ge 5 ] && break; sleep 1; done
WRITING=$(sudo docker inspect -f '{{.State.Running}}' bench-writer 2>/dev/null)   # must still run: write unfinished at stop
BYTES_BEFORE=$(sudo docker run --rm -v bench-stopwrite:/d:ro alpine:3 sh -c 'echo $(( $(cat /d/progress) * '"$CHUNK_MB"' * 1048576 ))')
SUM_BEFORE=$(sudo docker run --rm -v bench-stopwrite:/d:ro alpine:3 sh -c "head -c $BYTES_BEFORE /d/payload | sha256sum | cut -d' ' -f1")
T_STOP=$(ts); sudo systemctl stop docker docker.socket; measure while_docker_stopped >/dev/null
T_STOPPED=$(ts); sleep 5
sudo systemctl start docker; T_STARTED=$(ts); sleep 60
SIZE_AFTER=$(sudo docker run --rm -v bench-stopwrite:/d:ro alpine:3 sh -c 'stat -c %s /d/payload' 2>/dev/null || echo null)
SUM_AFTER=$(sudo docker run --rm -v bench-stopwrite:/d:ro alpine:3 sh -c "head -c $BYTES_BEFORE /d/payload | sha256sum | cut -d' ' -f1" 2>/dev/null || echo null)
WRITER_STATE=$(sudo docker inspect -f '{{.State.Status}}' bench-writer 2>/dev/null || echo missing)
WRITER_EXIT=$(sudo docker inspect -f '{{.State.ExitCode}}' bench-writer 2>/dev/null || echo null)
printf '{"scenario":"DOCKER_STOP_DURING_WRITE","write_start_utc":"%s","stop_utc":"%s","stopped_utc":"%s","start_utc":"%s","planned_bytes":%s,"confirmed_bytes_before_stop":%s,"writer_running_before_stop":"%s","writer_state_after":"%s","writer_exit_code":%s,"payload_size_after_B":%s,"prefix_sha256_before":"%s","prefix_sha256_after":"%s","prefix_intact":%s,"units":"B"}\n' \
  "$T_WRITE_START" "$T_STOP" "$T_STOPPED" "$T_STARTED" $((CHUNKS*CHUNK_MB*1048576)) "$BYTES_BEFORE" "$WRITING" "$WRITER_STATE" "$WRITER_EXIT" "${SIZE_AFTER:-null}" "$SUM_BEFORE" "$SUM_AFTER" "$([ "$SUM_BEFORE" = "$SUM_AFTER" ] && [ -n "$SUM_BEFORE" ] && echo true || echo false)" | tee "$OUT/docker-stop-receipt.json"
check write_unfinished_when_docker_stopped bash -c "[ '$WRITING' = true ] && [ '$BYTES_BEFORE' -gt 0 ] && [ '$BYTES_BEFORE' -lt $((CHUNKS*CHUNK_MB*1048576)) ]"
check prefix_checksum_intact_after_restart bash -c "[ -n '$SUM_BEFORE' ] && [ '$SUM_BEFORE' = '$SUM_AFTER' ]"
sudo docker rm -f bench-writer >/dev/null 2>&1; sudo docker volume rm -f bench-stopwrite >/dev/null 2>&1
snap after_docker_restart
check docker_recovered bash -c "sudo docker info >/dev/null 2>&1"
nr=$(svc_notrunning)
check services_back_after_docker_restart bash -c "[ $nr = 0 ]"
# reset
dc a down -v >/dev/null 2>&1; dc b down -v >/dev/null 2>&1
cd "${GITHUB_WORKSPACE:-/}"   # leave the loop disk before it is unmounted
sudo systemctl stop docker docker.socket; sudo systemctl stop containerd; sudo umount "$MNT"; sudo rm -f "$IMG" /etc/docker/daemon.json
if [ -f /etc/containerd/config.toml.bench-orig ]; then sudo mv /etc/containerd/config.toml.bench-orig /etc/containerd/config.toml; else sudo rm -f /etc/containerd/config.toml; fi
sudo systemctl start containerd; sudo systemctl start docker
check reset_restores_default_root bash -c "[ \"\$(sudo docker info --format '{{.DockerRootDir}}')\" = /var/lib/docker ]"
measure after_reset
duinfo after_reset
rm -rf "$ENVDIR"
{
echo "# Protocol bench-2369 v3 ($(ts))"
echo "Commit: $GITHUB_SHA  Ref: $GITHUB_REF_NAME  Run: $GITHUB_RUN_ID  LOOP_GB=$LOOP_GB HOST_RESERVE_GB=$HOST_RESERVE_GB"
echo; echo "## Levels"; echo "- Host = runner root /. Docker level = ext4 loop disk (${LOOP_GB} GiB) as Docker data-root. Updater measures the host (statfs of checkout dir) into the shared hornhoof-disk ledger."
echo; echo "## Checks"; cat "$OUT/checks.md"
echo; echo "## Measurements (bytes, UTC)"; echo '```'; cat "$M"; echo '```'
echo; echo "## Docker recovery after stop during write (receipt)"; echo '```'; cat "$OUT/docker-stop-receipt.json" 2>/dev/null; echo '```'
echo "Proves: Docker stopped during a running write of known size; after start the confirmed prefix is intact (sha256 before/after), services run again, host and Docker-level measurements taken before and after."
echo "Does not prove: that the product stops a write by quota or host reserve (the write goes into a volume on the loop disk, not through the product disk book; see scenarios Q10/Q20, RES, PAR of #2372)."
echo; echo "## Service states and updater host figures"; echo '```'; cat "$OUT/services.jsonl"; echo '```'
echo; echo "## Host usage outside the loop disk (bytes, du -sx)"; echo '```'; cat "$OUT/du.jsonl"; echo '```'
echo "Host free at start vs after reset: compare baseline_host_only and after_reset above; the difference must be explained by du.jsonl (before_all vs after_reset). Anything not explained there is unexplained."
echo "Full dd output of the ENOSPC step: enospc.txt."
echo; echo "## Admission scenarios (stand-admit.mjs of #2425)"; echo '```'; cat "$OUT/notes.txt" 2>/dev/null; echo '```'
echo "Files per scenario and company: admit/s1-*.jsonl (host_reserve), admit/s2-*.jsonl (budget_exhausted). The script is the author'"'"'s, still in Review at the time of writing; it needs the #2393 build in the image."
echo; echo "## Where the updater measures the host"
echo "HORNHOOF_SERVER_DIR (the setting named in bench-2369-setup.md) points at a copy of the checkout on the loop disk, so the updater figure follows the Docker disk. The runner root is measured separately (host_root in measurements.jsonl). Run 47833741364 had the folder on the runner root and the figure stayed constant (77185265664)."
echo; echo "## Not exercised / unconfirmed"
echo "- Whether the product reads the machine disk through HORNHOOF_SERVER_DIR in every deployment (the stand moves it to the loop disk to follow the Docker disk); db restarting on a full disk is a recorded finding, not masked."
echo "- Build cache and image layers are expected inside the loop disk because containerd root is moved to the loop disk before the first start; containerd_root_on_loop_disk and containerd_root_not_growing check it, not assumed. After the move the Docker level (loop) holds images and cache, so host growth during the build should be near zero; du.jsonl shows it."
echo "- Budgets (10/20 GB), rotation and the owner signal: no scenario or interface yet (#2372)."
echo "- Two projects share one hornhoof-disk ledger by fixed volume name; behavior under load is what this run observes, not a prior fact."
echo "- No separate Docker VM on a Linux runner; sparse loop file ties host and Docker figures. One run, synthetic only."
echo "- Setup link output was discarded (token); company creation checked by exit code only."
echo; echo "Failed checks: $FAILS"
} > "$P"
cat "$P"
[ "$FAILS" -eq 0 ]
