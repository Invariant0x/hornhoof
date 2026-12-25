# F91 step 1. A task with code on the joined computer's own subscription: the turns, the work on the ship, the
# hand-in and the first officer's acceptance.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
# The repository's certificate and key are made here and live as long as the walk.
CERT=$(mktemp -d)
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=gitstand -addext subjectAltName=DNS:gitstand -keyout "$CERT/key.pem" -out "$CERT/cert.pem" 2>/dev/null
docker run --rm --entrypoint cat "$IMG" /etc/ssl/certs/ca-certificates.crt > "$CERT/ca.crt"
cat "$CERT/cert.pem" >> "$CERT/ca.crt"
chmod 755 "$CERT"
chmod 644 "$CERT"/*
KEY=MADEUP-$(openssl rand -hex 10)
STUB=(--network-alias gitstand -v "$CERT:/cert:ro" -e KEY="$KEY")
SHIP=(-v "$CERT/ca.crt:/etc/ssl/certs/ca-certificates.crt:ro")
pair /stand/code/stub.mjs 1g "${SHIP[@]}"
NP=$(api walk-node GET /api/shared/providers/profiles | grep -o '"active":"[^"]*"' | cut -d'"' -f4)
node=$(docker exec -i -e NP="$NP" -e KEY="$KEY" walk-ship node --input-type=module - < "$WALKS/code/seed.mjs")

turn() { api walk-ship POST "/api/shared/machines/$node/providers/chat" '{"expectedProfile":"'"$NP"'","agentId":"dev","taskId":"t-code","message":"'"$1"'"}' | cut -c1-400; }
answered() { grep -q '"reply"' "$OUT/$1.txt"; }
excerpt() { head -c 200 "$OUT/$1.txt" | tr '\n' ' '; }
side() { docker logs walk-stub > "$OUT/side.txt" 2>&1; }
remote() { docker exec walk-stub git --git-dir=/tmp/repos/shop.git log --format=%s "${1:-task-t-code}"; }
left() { docker exec walk-node sh -c 'find /data /var/lib/hornhoof-private -path "*received/t-code*" 2>/dev/null | head -3'; }
mirror() { docker exec walk-ship sh -c 'git --git-dir="$(find /data /var/lib/hornhoof-private -type d -path "*mirrors*" -name "*.git" 2>/dev/null | head -1)" log --format=%s task-t-code'; }

turn MAKE-ONE > "$OUT/turn1.txt" 2>&1; side
point "the turn answered ($(excerpt turn1))" 'answered turn1'
point "it ran on the joined computer" 'grep -q "HOST $(docker inspect walk-node -f "{{.Config.Hostname}}")" "$OUT/side.txt"'
point "the work of the first turn is in the repository under the task branch" 'remote | grep -qx "work one"'
point "nothing of the copy stays on the joined computer" '[ -z "$(left)" ]'
turn MAKE-TWO > "$OUT/turn2.txt" 2>&1; side
point "the second turn answered ($(excerpt turn2))" 'answered turn2'
point "the second turn starts from the first and goes up too" 'remote | grep "^work" | head -2 | tr "\n" " " | grep -q "work two work one"'
point "the ship's own copy of the branch has both" 'mirror | grep "^work" | head -2 | tr "\n" " " | grep -q "work two work one"'
point "the copy there is without the old history (BEFORE 1 …)" 'grep -q "BEFORE 1 .*README.md.*old.txt" "$OUT/side.txt"'
turn MAKE-THREE > "$OUT/turn3.txt" 2>&1 &
t=$(date +%s); until docker logs walk-stub 2>&1 | grep -c -- "-> bash" | grep -qx 3; do sleep 1; [ $(($(date +%s)-t)) -lt 90 ] || break; done
sleep 5; docker restart -t 5 walk-ship >/dev/null; wait
up walk-ship
t=$(date +%s); until [ -n "$(left)" ] && sleep 45; do sleep 2; [ $(($(date +%s)-t)) -lt 60 ] || break; done
point "after the ship was restarted mid-turn the work is kept: in the copy on the joined computer, or already on the ship" '[ -n "$(left)" ] || remote | grep -qx "work three"'
# "task-busy" only says that the broken turn is still being ended there; the ship's queue asks again, and so does the walk.
sleep 10
for i in $(seq 9); do turn MAKE-FOUR > "$OUT/turn4.txt" 2>&1; grep -q task-busy "$OUT/turn4.txt" || break; echo "busy $i"; sleep 10; done
side
point "the next turn answered ($(excerpt turn4))" 'answered turn4'
point "nothing is lost: the work of the broken turn reached the ship with the next" 'mirror | grep "^work" | head -4 | tr "\n" " " | grep -q "work four work three work two work one"'

docker exec -i walk-ship node --input-type=module - < "$WALKS/code/hand.mjs"
task() { api walk-ship GET /api/project | tail -c +5 | docker exec -i walk-ship node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{const t=JSON.parse(s).records["shared/assignments"].value.items.find(i=>i.id==="t-hand");console.log(t.status, t.review?"review":"no-review", t.output?"result":"no-result")})'; }
t=$(date +%s); until [ "$(task)" = "done no-review result" ]; do sleep 3; [ $(($(date +%s)-t)) -lt 120 ] || break; done
point "the agent handed in and the first officer accepted: no review stands between ($(task))" '[ "$(task)" = "done no-review result" ]'
side
point "the first officer got one letter about the result" '[ $(grep -c "result letter about t-hand" "$OUT/side.txt") = 1 ]'
point "the work is in the repository under its task branch" 'remote task-t-hand | grep -qx "work five"'
docker logs walk-node > "$OUT/node.txt" 2>&1
found=$(docker exec walk-node sh -c "grep -rlE 'gitstand|$KEY' /data /var/lib/hornhoof-private /tmp 2>/dev/null" || true)
echo "found: $found"
point "no address of the repository and no key on the joined computer or in its log" '[ -z "$found" ] && ! grep -qE "gitstand|$KEY" "$OUT/node.txt"'
