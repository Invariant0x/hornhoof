# Shared by the walks: `bash stack/kit/walks/<name>/walk.sh IMAGE [OUT]`. A walk makes its own containers and volumes
# (walk-*) with the providers' names closed, prints PASS or FAIL a point and removes its stand. Logs go to OUT.
set -eo pipefail
WALKS="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IMG=${1:?image}
OUT=${2:-$(mktemp -d)}
NET=${NET:-walk-net}
MADE=()
# A walk adds docker options of pair's ship here.
SHIP=()
CLOSED=()
for h in hornhoof.org api.anthropic.com claude.ai console.anthropic.com platform.claude.com auth.openai.com chatgpt.com api.openai.com accounts.google.com openrouter.ai github.com; do
  CLOSED+=(--add-host "$h:127.0.0.1" --add-host "$h=::1")
done
# The stand never reaches the adb of the machine under it, with that person's real phones.
CLOSED+=(--add-host host.docker.internal:127.0.0.1)

down() {
  for c in "${MADE[@]}"; do
    docker logs "$c" > "$OUT/$c.log" 2>&1 || true
    docker cp "$c:/data/stub.log" "$OUT/$c-stub.log" >/dev/null 2>&1 || true
    docker rm -f "$c" >/dev/null || true
    docker volume rm "$c-data" "$c-private" >/dev/null 2>&1 || true
  done
  docker network rm $NET >/dev/null || true
}
trap down EXIT
# One left by a walk that was killed still has its containers: `run` puts them away by name.
docker network inspect $NET >/dev/null 2>&1 || docker network create $NET >/dev/null

# up NAME: waits for the ship and starts the model behind its agents, which ends with the container.
up() {
  for _ in $(seq 240); do
    if docker exec "$1" node -e 'fetch("http://127.0.0.1:8080/").then(()=>process.exit(0),()=>process.exit(1))'; then
      docker exec -d "$1" sh -c 'node /stand/model.mjs >>/data/stub.log 2>&1'
      for _ in $(seq 60); do
        docker exec "$1" node -e 'fetch("http://127.0.0.1:8765/v1/models").then(()=>process.exit(0),()=>process.exit(1))' && return
        sleep 1
      done
      echo "FAIL the model of $1 did not come up"
      return 1
    fi
    sleep 1
  done
  echo "FAIL $1 did not come up"
  return 1
}
# run NAME MEMORY [docker options...]: a ship as the installer starts it.
run() {
  local n=$1 m=$2
  shift 2
  MADE+=("$n")
  # A walk that was killed leaves its own: each starts from nothing.
  docker rm -f "$n" >/dev/null 2>&1 || true
  docker volume rm "$n-data" "$n-private" >/dev/null 2>&1 || true
  docker run -d --name "$n" --network $NET "${CLOSED[@]}" --memory "$m" --read-only --init --pids-limit 4096 \
    --tmpfs /tmp:rw,exec,nosuid,nodev,size=256m --cap-drop ALL --security-opt no-new-privileges --user 65532:65532 \
    -v "$n-data:/data" -v "$n-private:/var/lib/hornhoof-private" -v "$WALKS:/stand:ro" \
    -e HORNHOOF_FRPC_PATH= -e HORNHOOF_INSTANCE="$n" -e HORNHOOF_MACHINE_NAME="$n" "$@" "$IMG" >/dev/null
  up "$n"
}
# A joined computer counts its host as given here, not as the machine under the walk.
HOST=(-e HORNHOOF_HOST_CPUS=8 -e HORNHOOF_HOST_MEMORY=8589934592 -e HORNHOOF_CPU_PERCENT=50 -e HORNHOOF_RAM_PERCENT=50)
ip() { docker inspect "$1" -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}'; }
# api NAME METHOD PATH [json]: as the captain at the ship itself.
api() {
  local n=$1
  shift
  docker exec -i "$n" node --input-type=module - "$@" < "$WALKS/api.mjs"
}
door() {
  local net
  net=$(docker network inspect $NET -f '{{(index .IPAM.Config 0).Subnet}}')
  api "$1" POST /api/shared/machines/fleet/door "{\"enabled\":true,\"bind\":\"$(ip "$1")\",\"cidr\":\"$net\",\"port\":7443}"
}
# local_profile NAME: a local-model sign-in at the model of the walks. By the container's own name: a ship in a
# container takes "localhost" for the machine under it, and the core takes no name that leads to a loopback.
local_profile() {
  api "$1" POST /api/shared/providers/profiles "{\"action\":\"add\",\"kind\":\"local_model\",\"name\":\"Stub\",\"protocol\":\"openai\",\"baseUrl\":\"http://$1:8765/v1\",\"model\":\"stub-1\",\"key\":\"\"}"
}
# pair NODE_MEMORY [docker options of the node...]: walk-ship and walk-node joined to it.
pair() {
  local memory=$1
  shift
  run walk-ship 1g "${SHIP[@]}"
  run walk-node "$memory" "${HOST[@]}" "$@"
  api walk-ship POST /api/shared/membership/setup '{"name":"Stand","email":"stand@example.com","password":"stand-password"}'
  door walk-ship
  docker exec -i walk-ship node --input-type=module - < "$WALKS/join.mjs" | docker exec -i walk-node /app/app-server machines join
  docker restart walk-node >/dev/null
  up walk-node
  sleep 5
  local_profile walk-ship
  api walk-node POST /api/shared/membership/setup '{"name":"Stand Node","email":"node@example.com","password":"stand-password"}'
  local_profile walk-node
}
# active NAME: the profile last added on that computer.
active() { api "$1" GET /api/shared/providers/profiles | grep -o '"active":"[^"]*"' | cut -d'"' -f4; }
# Without pipefail: `grep -q` leaves early and that is no failure of the writer.
point() { if (set +o pipefail; eval "$2") >/dev/null 2>&1; then echo "PASS $1"; else echo "FAIL $1"; fi; }
