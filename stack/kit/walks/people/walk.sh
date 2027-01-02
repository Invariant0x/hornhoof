# People. An agent's reminder by the ship's functions, kept over a restart, unseen by another.
# F101: a member with a computer and subscriptions is taken out. The ship and the member's computer.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
step() { docker exec -i walk-ship node "/stand/people/$1.mjs" "${@:2}" 2>&1; }
run walk-ship 1000m
IP=$(ip walk-ship)
step a
docker restart -t 5 walk-ship >/dev/null
up walk-ship
[ "$(ip walk-ship)" = "$IP" ] || echo "FAIL the ship changed its address on restart"
step b
door walk-ship
# The line is made once the door is on: the door names itself in it.
LINE=$(docker exec -i walk-ship node /stand/people/line.mjs)
run walk-node 600m "${HOST[@]}"
echo "$LINE" | docker exec -i walk-node /app/app-server machines join
docker restart -t 5 walk-node >/dev/null
up walk-node
sleep 4
api walk-node POST /api/shared/membership/setup '{"name":"Olga Stand","email":"olga-home@example.test","password":"stand-password"}'
NP=$(local_profile walk-node | grep -o '"active":"[^"]*"' | cut -d'"' -f4)
step c "$NP"
