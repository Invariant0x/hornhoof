# A long turn on the joined computer on its own subscription, the ship restarted in the middle; the turns are counted
# at the model stub.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
pair /stand/own/stub.mjs 1g
NP=$(api walk-node GET /api/shared/providers/profiles | grep -o '"active":"[^"]*"' | cut -d'"' -f4)
node=$(docker exec -i -e NP="$NP" walk-ship node --input-type=module - < "$WALKS/own/seed.mjs")
turns() { docker logs walk-stub 2>&1 | grep -c -- '-> bash'; }
state() { api walk-ship GET /api/shared/inbox/dev/letters/s-long | grep -o '"deliveryState":"[^"]*"' | cut -d'"' -f4; }
api walk-ship POST /api/shared/inbox/dev/send '{"id":"s-long","text":"LONG-TURN","binding":{"subscriptionId":"sub-node","profileId":"'"$NP"'","machineId":"'"$node"'"}}'
t=$(date +%s); until [ "$(turns)" -ge 1 ]; do sleep 2; [ $(($(date +%s)-t)) -lt 120 ] || break; done
start=$(date +%s); point "the turn began on the joined computer" '[ $(turns) = 1 ]'
sleep 5; docker restart -t 3 walk-ship >/dev/null; echo "ship restarted $(($(date +%s)-start)) s into the turn"
while [ $(($(date +%s)-start)) -lt 75 ]; do sleep 3; done
echo "$(($(date +%s)-start)) s: turns $(turns), letter $(state)"
point "while the first turn runs there is exactly one" '[ $(turns) = 1 ]'
t=$(date +%s); until [ "$(state)" = completed ]; do sleep 3; [ $(($(date +%s)-t)) -lt 200 ] || break; done
echo "$(($(date +%s)-start)) s: turns $(turns), letter $(state)"
point "one turn in all, the letter answered with the computer's kept answer" '[ "$(state)" = completed ] && [ $(turns) = 1 ]'
