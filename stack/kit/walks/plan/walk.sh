# The plan: a PDF and a link to the officer, the plan, a yes, and the performer's letter names the file. The person's
# side is page.mjs in Chromium: PLAYWRIGHT names the folder where playwright is installed.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
# The plan hires: four agents at their programs do not fit in 2g.
run walk-ship 4g -p 127.0.0.1::8080
docker exec -i walk-ship node --input-type=module - < "$WALKS/plan/seed.mjs"
node "$WALKS/plan/page.mjs" "${PLAYWRIGHT:?}" "http://$(docker port walk-ship 8080 | head -1)" "$OUT"
