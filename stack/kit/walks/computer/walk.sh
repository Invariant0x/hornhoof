# An agent on a joined computer, its turns run by that computer's program: `bash walk.sh IMAGE [OUT] [own]`. A letter,
# a task with code there and back, the computer gone in a turn and back, the computer removed in a turn. `own`: the
# computer has a captain and an agent of its own under the same name as the ship's, whose turn must go on.
NET=walk-computer
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh" "$1" "$2"
. "$WALKS/clients/plant.sh"
mkdir -p "$OUT"
SHIP_NAME=walk-computer-ship NODE_NAME=walk-computer-node STUB_NAME=walk-computer-stub GIT_NAME=walk-computer-git
docker network rm "$NET" >/dev/null
docker network create --internal "$NET" >/dev/null
CERT=$(mktemp -d)
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=gitstand -addext subjectAltName=DNS:gitstand -keyout "$CERT/key.pem" -out "$CERT/cert.pem" 2>/dev/null
docker run --rm --entrypoint cat "$IMG" /etc/ssl/certs/ca-certificates.crt > "$CERT/ca.crt"
cat "$CERT/cert.pem" >> "$CERT/ca.crt"
chmod 755 "$CERT"
chmod 644 "$CERT"/*
MADE+=("$STUB_NAME" "$GIT_NAME")
docker run -d --name "$STUB_NAME" --network "$NET" --network-alias stub --memory 200m -v "$WALKS:/stand:ro" --entrypoint node "$IMG" /stand/clients/model.mjs >/dev/null
docker run -d --name "$GIT_NAME" --network "$NET" --network-alias gitstand -v "$WALKS:/stand:ro" -v "$CERT:/cert:ro" --entrypoint node "$IMG" /stand/clients/git.mjs >/dev/null
run "$SHIP_NAME" 2g "${PROGRAM[@]}" -v "$CERT/ca.crt:/etc/ssl/certs/ca-certificates.crt:ro"
run "$NODE_NAME" 2g "${HOST[@]}" "${PROGRAM[@]}"
api "$SHIP_NAME" POST /api/shared/membership/setup '{"name":"Stand","email":"stand@example.com"}'
# The computer has nobody of its own (a ship's order ends everything on one that is put out), so it cannot be asked
# for the client: the ship's is carried over.
docker network connect bridge "$SHIP_NAME"
fetch_claude "$SHIP_NAME"
docker network disconnect bridge "$SHIP_NAME"
until ! docker exec "$SHIP_NAME" sh -c "find /var/lib/hornhoof-private/clients -name package.tgz | grep -q ."; do sleep 2; done
sleep 5
docker exec "$SHIP_NAME" tar -C /var/lib/hornhoof-private/clients -cf - . | docker exec -i "$NODE_NAME" tar -C /var/lib/hornhoof-private/clients -xf -
door "$SHIP_NAME"
docker exec -i "$SHIP_NAME" node --input-type=module - < "$WALKS/join.mjs" | docker exec -i "$NODE_NAME" /app/app-server machines join
docker restart "$NODE_NAME" >/dev/null
up "$NODE_NAME"
sleep 5
plant_claude "$SHIP_NAME" >/dev/null
profile=p18f3e24000000001
put "$NODE_NAME" "/var/lib/hornhoof-private/provider/claude/$profile/claude-oauth-token" sk-ant-oat01-made-up
put "$NODE_NAME" "/data/provider/profiles.json" '{"active":"'"$profile"'","profiles":[{"id":"'"$profile"'","name":"Walk","kind":"claude","calls":0,"limit":0,"week":0,"confirmed":true}]}'
docker restart "$NODE_NAME" >/dev/null
up "$NODE_NAME"
plant_repo "$SHIP_NAME"
docker exec "$SHIP_NAME" node -e 'fetch("https://registry.npmjs.org/",{signal:AbortSignal.timeout(8000)}).then(()=>process.exit(1),()=>process.exit(0))' ||
  { echo "FAIL the stand has a way out"; exit 1; }
cases() { docker exec -i "$SHIP_NAME" node --input-type=module - "$profile" "$(ip "$NODE_NAME")" "$1" < "$WALKS/computer/cases.mjs"; }
at_model() { for _ in $(seq 120); do docker logs "$STUB_NAME" 2>&1 | grep -q "turn.*slow $1" && return; sleep 1; done; echo "FAIL no turn reached the model (SLOW$1)"; }
if [ "${3:-}" = own ]; then
  api "$NODE_NAME" POST /api/shared/membership/setup '{"name":"Stand Node","email":"node@example.com"}'
  own() { docker exec -i "$NODE_NAME" node --input-type=module - "$profile" - "$1" < "$WALKS/computer/cases.mjs"; }
  own own-crew
fi
cases crew
cases letter
cases task
point "the work of the turn is in the repository under the task branch" 'docker exec "$GIT_NAME" git --git-dir=/tmp/repos/shop.git log --format=%s task-t-code | grep -qx "work ONE"'
point "nothing of the copy stays on the joined computer" '[ -z "$(docker exec "$NODE_NAME" sh -c "find /data /var/lib/hornhoof-private -path \"*received/t-code*\" 2>/dev/null | head -1")" ]'
point "no address of the repository on the joined computer" '[ -z "$(docker exec "$NODE_NAME" sh -c "grep -rl gitstand /data /var/lib/hornhoof-private /tmp 2>/dev/null")" ]'
cases away-send
at_model 40
docker pause "$NODE_NAME" >/dev/null
sleep 90
docker unpause "$NODE_NAME" >/dev/null
cases away-check
cases gone-send
at_model 60
[ "${3:-}" != own ] || { own own-send; at_model 75; }
cases gone-check
point "the program of the computer put out stopped the turn" 'docker exec "$NODE_NAME" node -e "require(\"http\").get({socketPath:\"/data/aicore/socket\",path:\"/v1/events?after=0\"},(r)=>{let s=\"\";r.on(\"data\",(c)=>s+=c).on(\"end\",()=>process.exit(JSON.parse(s).turns.some((t)=>t.state===\"stopped\")?0:1))})"'
if [ "${3:-}" = own ]; then
  own own-check
  # The stand-in keeps the agents in its state, the core's program a file each.
  point "two miras: each works at a desk of its own" 'docker exec "$NODE_NAME" python3 -I -c "
import glob, json, os
f = \"/data/aicore/state.json\"
if os.path.exists(f):
    agents = json.load(open(f))[\"agents\"]
else:
    agents = {os.path.basename(p)[:-5]: json.load(open(p)) for p in glob.glob(\"/data/aicore/runtime/agents/*.json\")}
def work(v):
    return v.get(\"work\") or next(filter(None, (work(x) for x in v.values() if isinstance(x, dict))), None)
desks = {k: work(v) for k, v in agents.items() if \":\" not in k}
print(desks)
assert len(desks) == 2 and len(set(desks.values())) == 2 and all(desks.values())"'
fi
docker logs "$NODE_NAME" > "$OUT/node.txt" 2>&1
