# An agent on a joined computer, over the new core. Its terminal and its subscription are with that computer's core; a
# letter is answered; the page shows and takes keys; a file the agent hands in comes by the ship's tool; the ship and
# the computer restarted lose no letter and type none twice; a computer that is away keeps the letter waiting and says
# why; so does a pause; an agent on a key added for that computer answers and does a task in its copy there; an agent moved
# away is called off where it was; a subscription moves or is copied with its agent (F98); a computer put out keeps no agent. The provider is a stand-in, the network has no way out.
# `bash stack/kit/walks/computer/walk.sh IMAGE [OUT]`
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
docker build -q -t "walk-computer-image" --build-arg IMAGE="$IMG" -f "$WALKS/letter/stand.Dockerfile" \
  --build-context pins="$WALKS/.." "$WALKS/letter" >/dev/null
IMG=walk-computer-image
docker network rm "$NET" >/dev/null
docker network create --internal "$NET" >/dev/null
run walk-ship 2g
run walk-node 2g "${HOST[@]}"
api walk-ship POST /api/shared/membership/setup '{"name":"Stand","email":"stand@example.com","password":"stand-password"}' >/dev/null
api walk-node POST /api/shared/membership/setup '{"name":"Stand Node","email":"node@example.com","password":"stand-password"}' >/dev/null
door walk-ship >/dev/null
docker exec -i walk-ship node --input-type=module - < "$WALKS/join.mjs" | docker exec -i walk-node /app/app-server machines join >/dev/null
docker restart walk-node >/dev/null
up walk-node

provider() { docker exec -d walk-node sh -c 'ECHO=1 node /stand/letter/provider.mjs >>/data/stub.log 2>&1'; }
there() { docker exec -i walk-node node --input-type=module - "$@" < "$WALKS/computer/there.mjs"; }
provider
NP=$(there sign | tee /dev/stderr | grep '^profile ' | cut -d' ' -f2)
cases() { docker exec -i walk-ship node --input-type=module - "$NP" "$1" < "$WALKS/computer/cases.mjs"; }
cases crew
cases letter
cases page
cases file
point "the terminal and the talk are at the joined computer's core, none at the ship's" \
  'docker exec walk-node sh -c "grep -rqa ALPHA /data/aicore" && ! docker exec walk-ship sh -c "grep -rqa index.jsonl /data/aicore"'
docker restart -t 3 walk-ship >/dev/null
up walk-ship
cases restarted
docker restart -t 3 walk-node >/dev/null
up walk-node
provider
cases computer
docker pause walk-node >/dev/null
cases away
docker unpause walk-node >/dev/null
cases back
cases pause
# The core takes a model at a private address of its network, and 127.0.0.1 is read as the host's here.
docker exec -d walk-node sh -c 'sed s/8765,/8766,/ /stand/model.mjs >/tmp/model.mjs && node /tmp/model.mjs >>/data/stub.log 2>&1'
until docker exec walk-node curl -so /dev/null http://127.0.0.1:8766/v1/models; do sleep 1; done
cases key
cases task
# Moved from the joined computer to the ship's own while that computer is away.
docker exec -d walk-ship sh -c 'ECHO=1 node /stand/letter/provider.mjs >>/data/stub.log 2>&1'
SP=$(docker exec -i walk-ship node --input-type=module - sign < "$WALKS/computer/there.mjs" | tee /dev/stderr | grep '^profile ' | cut -d' ' -f2)
moving() { docker exec -i walk-ship node --input-type=module - "$NP" "$1" "$SP" < "$WALKS/computer/cases.mjs"; }
moving midturn
# The round of each minute calls her off once her turn has ended.
sleep 90
point "the computer she left in a turn runs no program of hers afterwards" \
  'docker exec walk-node sh -c "! cat /proc/[0-9]*/comm 2>/dev/null | grep -qx claude"'
moving return
docker pause walk-node >/dev/null
moving moving
docker unpause walk-node >/dev/null
cases moved
point "the computer she left runs no program of hers and was typed no letter of the move" \
  'docker exec walk-node sh -c "! grep -qa MOVING /data/stub.log && ! cat /proc/[0-9]*/comm 2>/dev/null | grep -qx claude"'
moving leftdone
# F98: the subscription moves with the agent.
moving stays
moving carry
point "the letter after the move went to the provider from the ship" 'docker exec walk-ship grep -q CARRIED /data/stub.log'
CP=$(cases copy | tee /dev/stderr | grep '^profile ' | cut -d' ' -f2)
docker pause walk-node >/dev/null
docker exec -i walk-ship node --input-type=module - "$NP" offline "$CP" < "$WALKS/computer/cases.mjs"
docker unpause walk-node >/dev/null
point "the ship's log says which subscription moved, and neither log has a token or the key of the stand" \
  'docker logs walk-ship 2>&1 | grep -q "sign-in moved" && ! { docker logs walk-ship; docker logs walk-node; } 2>&1 | grep -qE "walk-(access|refresh|key)-[0-9]"'
cases out
there gone
