# A long turn on the joined computer on its own subscription, the ship restarted in the middle; the turns are counted
# at the model stub.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
pair /stand/own/stub.mjs 1g
NP=$(active walk-node)
node=$(docker exec -i -e NP="$NP" walk-ship node --input-type=module - < "$WALKS/own/seed.mjs")
api walk-ship POST /api/shared/inbox/dev/send '{"id":"s-long","text":"LONG-TURN","binding":{"subscriptionId":"sub-node","profileId":"'"$NP"'","machineId":"'"$node"'"}}'
t=$(date +%s); until [ "$(turns)" -ge 1 ]; do sleep 2; [ $(($(date +%s)-t)) -lt 120 ] || break; done
start=$(date +%s); point "the turn began on the joined computer" '[ $(turns) = 1 ]'
sleep 5; docker restart -t 3 walk-ship >/dev/null; echo "ship restarted $(($(date +%s)-start)) s into the turn"
while [ $(($(date +%s)-start)) -lt 75 ]; do sleep 3; done
echo "$(($(date +%s)-start)) s: turns $(turns), letter $(state dev s-long)"
point "while the first turn runs there is exactly one" '[ $(turns) = 1 ]'
t=$(date +%s); until [ "$(state dev s-long)" = completed ]; do sleep 3; [ $(($(date +%s)-t)) -lt 200 ] || break; done
echo "$(($(date +%s)-start)) s: turns $(turns), letter $(state dev s-long)"
point "one turn in all, the letter answered with the computer's kept answer" '[ "$(state dev s-long)" = completed ] && [ $(turns) = 1 ]'
