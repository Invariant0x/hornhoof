# The first officer writes tasks under agreed sub-goals and accepts a result of the team. A ship of its own with a
# stand-in model, one line a point. A window that runs out prints SLOW before the FAIL it causes.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
MADE+=(walk-stub)
docker run -d --name walk-stub --network $NET --network-alias gitstand --memory 256m -v "$WALKS:/stand:ro" --entrypoint node "$IMG" /stand/officer/stub.mjs >/dev/null
# 4g: a line waits while less than 1000 MB is free for it, and with 2g the letters about the board came late.
run walk-ship 4g
walk() { docker exec -i walk-ship node --input-type=module - "$1" < "$WALKS/officer/steps.mjs"; }
api walk-ship POST /api/shared/membership/setup '{"name":"Stand","email":"stand@example.com"}'
local_profile walk-ship gitstand
walk seed
walk first
walk ask
docker restart -t 0 walk-ship >/dev/null
up walk-ship
walk after-restart
walk pause
walk accept
# Why a letter came late: the turns the ship refused or lost.
docker logs -t walk-ship 2>&1 | grep "inbox: a turn" | tail -5 | cut -c12-220 | sed "s/^/LOG /" || true
