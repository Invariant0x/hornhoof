# The clients of the image against the model stub, seen from outside: `bash walk.sh IMAGE [OUT] CLIENT [quiet]`,
# CLIENT: claude, codex, kimi, opencode or antigravity. Walks of different clients run side by side. No account: the sign-ins
# are made up, and no letter is written while the ship can reach anything but the stub.
NAME=${3:?client}
NET=walk-clients-$NAME
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh" "$1" "$2"
. "$WALKS/clients/plant.sh"
mkdir -p "$OUT"
case $NAME in claude) PROVIDER=Claude ;; kimi) PROVIDER=Kimi ;; antigravity) PROVIDER=Antigravity ;; codex) PROVIDER=Codex ;; opencode) PROVIDER="Local model" ;; esac
SHIP_NAME=walk-$NAME-ship STUB_NAME=walk-$NAME-stub
docker rm -f "$STUB_NAME" walk-$NAME-git >/dev/null 2>&1 || true
# `lib.sh` made an ordinary network: replaced by one with no way out.
docker network rm "$NET" >/dev/null
docker network create --internal "$NET" >/dev/null
MADE+=("$STUB_NAME")
docker run -d --name "$STUB_NAME" --network "$NET" --network-alias stub --memory 200m -v "$WALKS:/stand:ro" --entrypoint node "$IMG" /stand/clients/model.mjs >/dev/null
OPTS=()
case $NAME in
claude)
  # 113, 145: the whole walk stands past the quota of the data.
  OPTS=(-e APP_DATA_QUOTA_BYTES=100000000 "${PROGRAM[@]}")
  ;;
opencode)
  # 38: the repository of the task; its certificate is made here and lives as long as the walk.
  CERT=$(mktemp -d)
  openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=gitstand -addext subjectAltName=DNS:gitstand -keyout "$CERT/key.pem" -out "$CERT/cert.pem" 2>/dev/null
  docker run --rm --entrypoint cat "$IMG" /etc/ssl/certs/ca-certificates.crt > "$CERT/ca.crt"
  cat "$CERT/cert.pem" >> "$CERT/ca.crt"
  chmod 755 "$CERT"
  chmod 644 "$CERT"/*
  MADE+=(walk-$NAME-git)
  docker run -d --name walk-$NAME-git --network "$NET" --network-alias gitstand -v "$WALKS:/stand:ro" -v "$CERT:/cert:ro" --entrypoint node "$IMG" /stand/clients/git.mjs >/dev/null
  OPTS=(-v "$CERT/ca.crt:/etc/ssl/certs/ca-certificates.crt:ro")
  ;;
esac
# Antigravity's gateway mode takes its address from the environment, which the ship hands to no console: a
# wrapper in the client's place says it. `AGY`: the client's own file (arm64), which no image carries.
if [ $NAME = antigravity ]; then
  OPTS=(-v "${AGY:?the Antigravity client}:/opt/agy/antigravity:ro" -v "$WALKS/clients/antigravity.sh:/opt/agy/walk.sh:ro" -e HORNHOOF_ANTIGRAVITY_BIN=/opt/agy/walk.sh)
fi
run "$SHIP_NAME" 4g ${OPTS[@]+"${OPTS[@]}"}
api "$SHIP_NAME" POST /api/shared/membership/setup '{"name":"Stand","email":"stand@example.com"}'
# A client that is in no layer of the image is fetched from its publisher first, before any made-up key exists.
# An image that carries Claude Code (a local one, for a machine with no way out) needs no download.
CARRIED=; docker exec "$SHIP_NAME" test -x /usr/local/bin/claude && CARRIED=1
case $NAME$CARRIED in
claude)
  docker network connect bridge "$SHIP_NAME"
  fetch_claude "$SHIP_NAME"
  docker network disconnect bridge "$SHIP_NAME"
  ;;
esac
profile=$("plant_$NAME" "$SHIP_NAME")
api "$SHIP_NAME" GET /api/shared/providers/profiles
docker exec "$SHIP_NAME" node -e 'fetch("https://registry.npmjs.org/",{signal:AbortSignal.timeout(8000)}).then(()=>process.exit(1),()=>process.exit(0))' ||
  { echo "FAIL the stand has a way out"; exit 1; }
cases() { docker exec -i "$SHIP_NAME" node --input-type=module - "$profile" "$PROVIDER" "$1" < "$WALKS/clients/cases.mjs" | sed -l "s/^\(PASS\|FAIL\) /\1 $NAME /"; }
cases common
# A turn of `THIS_WORD` is at the model.
at_model() { for _ in $(seq 600); do docker logs "$STUB_NAME" 2>&1 | grep -q "turn.*slow $1" && return; sleep 1; done; }
point "$NAME turns go to the core's program" 'has_program "$SHIP_NAME"'
cases talk
cases terminal
cases program-send
at_model 20
kill_program "$SHIP_NAME"
cases program-check
cases kill-send
at_model 30
docker kill "$SHIP_NAME" >/dev/null
docker start "$SHIP_NAME" >/dev/null
up "$SHIP_NAME"
cases kill-check
docker restart "$SHIP_NAME" >/dev/null
up "$SHIP_NAME"
cases still
cases stop-send
at_model 45
cases stop-check
# The cut: the request is out, the ship's program stands still while the client gets its answer and keeps it,
# then the computer dies and starts anew.
cases cut-send
for _ in $(seq 240); do docker logs "$STUB_NAME" 2>&1 | grep -q 'turn.*slow 25' && break; sleep 1; done
docker exec "$SHIP_NAME" sh -c 'for p in /proc/[0-9]*; do [ "$(cat $p/comm)" = app-server ] && kill -STOP ${p#/proc/}; done; true'
sleep 40
docker kill "$SHIP_NAME" >/dev/null
docker start "$SHIP_NAME" >/dev/null
up "$SHIP_NAME"
cases cut-check
case $NAME in opencode) cases long ;; esac
# 16, 26, 56: a new name, then the computer starts anew with a third of one processor.
cases role
docker update --cpus 0.3 "$SHIP_NAME" >/dev/null
docker restart "$SHIP_NAME" >/dev/null
up "$SHIP_NAME"
cases slow
docker update --cpus 10 "$SHIP_NAME" >/dev/null
# 107: the sizes of what ran are printed beside the verdict.
docker update --memory 2g --memory-swap 2g "$SHIP_NAME" >/dev/null
cases crowd
point "$NAME 107 nothing was killed for memory" '[ "$(docker inspect "$SHIP_NAME" -f "{{.State.OOMKilled}}")" = false ]'
docker top "$SHIP_NAME" -eo pid,rss,comm | sed "s/^/... /"
case $NAME in
claude)
  [ -z "$CARRIED" ] || { echo "SKIP claude 113, 145: the client is in the image, none was downloaded"; }
  [ -n "$CARRIED" ] || {
  point "claude 113 past the quota the client was downloaded and turns ran" 'docker logs "$SHIP_NAME" 2>&1 | grep -q "pressure level" && has_client "$SHIP_NAME"'
  old_client "$SHIP_NAME"
  docker restart "$SHIP_NAME" >/dev/null
  up "$SHIP_NAME"
  sleep 30
  point "claude 145 the old version goes at the limit of space, the used one stays" '! has_old_client "$SHIP_NAME" && has_client "$SHIP_NAME"'
  }
  ;;
opencode)
  plant_repo "$SHIP_NAME"
  cases task
  ;;
esac
# Last but the silence: the subscription stays used up.
cases limit
[ "${4:-}" != quiet ] || cases quiet
