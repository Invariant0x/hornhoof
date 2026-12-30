# The first officer writes a task under an agreed sub-goal, the performer gets its letter and finishes it, the officer
# accepts the result. The board survives a restart.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
run walk-ship 4g
walk() { docker exec -i walk-ship node --input-type=module - "$1" < "$WALKS/officer/steps.mjs"; }
walk seed
walk task
docker restart -t 0 walk-ship >/dev/null
up walk-ship
walk accept
