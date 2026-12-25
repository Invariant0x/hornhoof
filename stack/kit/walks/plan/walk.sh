# The plan: a PDF and a link to the officer, the plan, a yes, and the performer's letter names the file. The person's
# side is page.mjs in Chromium: PLAYWRIGHT names the folder where playwright is installed.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
MADE+=(walk-stub)
docker run -d --name walk-stub --network $NET --network-alias stub --memory 150m -v "$WALKS:/stand:ro" --entrypoint node "$IMG" /stand/model.mjs /stand/plan/stub.mjs >/dev/null
run walk-ship 2g -p 127.0.0.1::8080
docker exec -i walk-ship node --input-type=module - < "$WALKS/plan/seed.mjs"
node "$WALKS/plan/page.mjs" "${PLAYWRIGHT:?}" "http://$(docker port walk-ship 8080 | head -1)" "$OUT"
