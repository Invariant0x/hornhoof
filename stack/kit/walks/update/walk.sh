# The update of a release, as the card in Settings does it: `walk.sh OLD_IMAGE OUT`, with NEW_FILES the folder
# `release.sh image` wrote and MODE `window` (the button) or `auto` (by itself). A ship and a joined computer on the
# published release take the new one while their agents are in a long command; then, in the window, two broken releases.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
: "${NEW_FILES:?}" "${MODE:?}"
trap '[ -n "${ready:-}" ] || echo "FAIL the stand of mode $MODE was not prepared: nothing was walked"; down' EXIT

read -r _ commit level new < "$NEW_FILES/linux-arm64.image"
bad_sha=${new%.*}.$((${new##*.} + 1))
dies=${new%.*}.$((${new##*.} + 2))
www=$(mktemp -d)
chmod 755 "$www"
# offer VERSION ARCHIVE SHA256: the release joins the list the ship asks for.
offer() {
  printf '{"version":"%s","commit":"%s","image":%s,"files":{"linux-arm64":{"name":"%s","size":%s,"sha256":"%s"}}}' \
    "$1" "$commit" "$level" "$2" "$(wc -c < "$www/$2" | tr -d ' ')" "$3" > "$www/release-$1.json"
  node -e 'const fs=require("fs"),[file,v,name]=process.argv.slice(1);const list=fs.existsSync(file)?JSON.parse(fs.readFileSync(file)):[];const url=(n)=>"http://releases:8000/"+n;list.push({tag_name:"v"+v,assets:[{name:"release.json",browser_download_url:url("release-"+v+".json")},{name,browser_download_url:url(name)}]});fs.writeFileSync(file,JSON.stringify(list))' "$www/list.json" "$1" "$2"
  chmod 644 "$www"/*
  # Copied in, not shared: through a folder shared with a Mac a rewritten file comes cut off and a renamed one is
  # missing for a moment.
  for f in "$2" "release-$1.json" list.json; do docker cp -q "$www/$f" "walk-releases:/www/$f"; done
  for _ in $(seq 60); do
    docker exec walk-releases node -e 'fetch("http://127.0.0.1:8000/list.json").then((r)=>r.json()).then((l)=>process.exit(l.some((r)=>r.tag_name==="v"+process.argv[1])?0:1),()=>process.exit(1))' "$1" && return
    sleep 1
  done
  echo "FAIL the release $1 is not served"
  return 1
}
archive=hornhoof-$new-linux-arm64.tar.gz
cp "$NEW_FILES/$archive" "$www/"
chmod 644 "$www"/*

releases=(-e HORNHOOF_RELEASES=http://releases:8000/list.json --restart unless-stopped)
MADE+=(walk-releases)
docker run -d --name walk-releases --network $NET --network-alias releases --memory 150m -v "$WALKS:/stand:ro" -w /www --entrypoint node "$IMG" /stand/update/stub.mjs >/dev/null
SHIP=("${releases[@]}")
pair 600m "${releases[@]}"
SP=$(active walk-ship)
NP=$(active walk-node)
node=$(docker exec -i -e NP="$NP" walk-ship node --input-type=module - < "$WALKS/update/seed.mjs")
ready=1

status() { api walk-ship GET /api/shared/settings/update | tail -1; }
# letter AGENT ID TEXT: mira sits on the ship, tom on the joined computer.
letter() {
  api walk-ship POST /api/shared/inbox/send "{\"id\":\"$2\",\"to\":[\"$1\"],\"text\":\"$3\"}" | tail -1 | head -c 120
  echo
}
# answered AGENT WORD: the agent wrote back with the word, at the latest in two minutes.
answered() {
  local until=$((SECONDS + 120))
  until api walk-ship GET "/api/shared/inbox/letters?with=$1" | grep -q "done: $2"; do
    [ $SECONDS -lt $until ] || { echo "$1 $2: no answer"; return 1; }
    sleep 3
  done
}
# send AGENT ID TEXT: as `letter`, again with the same id until a ship takes it.
send() {
  for _ in $(seq 120); do
    api walk-ship POST /api/shared/inbox/send "{\"id\":\"$2\",\"to\":[\"$1\"],\"text\":\"$3\"}" 2>/dev/null | grep -q '^201' && return
    sleep 1
  done
  echo "$1 $3: not taken"
  return 1
}
# once AGENT WORD: one answer with the word, not two.
once() { [ "$(api walk-ship GET "/api/shared/inbox/letters?with=$1" | grep -o "done: $2" | wc -l)" -eq 1 ]; }
# Its command runs until /tmp/enough is there, and only a command that was not cut says the word.
long() { echo "sh while [ ! -e /tmp/enough ]; do sleep 1; done; echo done: \$(echo $1)"; }
# runs CONTAINER PATH: the server of that path is what runs there.
runs() { docker exec "$1" sh -c 'for p in /proc/[0-9]*; do readlink $p/exe 2>/dev/null; done' | grep -c "$2"; }
record() { docker exec "$1" cat /var/lib/hornhoof-private/update/record.json 2>/dev/null; }
show() { for c in walk-ship walk-node; do echo "$c restarts=$(docker inspect "$c" -f '{{.RestartCount}}') record=$(record "$c")"; done; echo "status: $(status)"; }
data() {
  point "$1: the crew is there" 'api walk-ship GET /api/project | grep -q "\"name\":\"Mira\"" && api walk-ship GET /api/project | grep -q "\"name\":\"Tom\""'
  point "$1: every letter is answered" 'answered mira ONE && answered tom TWO && answered mira THREE && answered tom FOUR'
}
takes() { [ "$(runs "$1" "/versions/$new/app-server")" -ge 1 ]; }
# comes CONTAINER: waits for the new version there and starts the model again, which the restart ended.
comes() {
  for _ in $(seq 100); do
    takes "$1" 2>/dev/null && break
    sleep 3
  done
  up "$1"
}

# A program an agent leaves running by itself, a collector say: `left CONTAINER` is its process.
left() { docker exec "$1" tmux -L left list-panes -a -F '#{pane_pid}' 2>/dev/null; }
for c in walk-ship walk-node; do docker exec "$c" tmux -L left new-session -d 'sleep 100000'; done
left_before="$(left walk-ship) $(left walk-node)"

letter mira m1 ONE
letter tom t1 TWO
answered mira ONE || true
answered tom TWO || true
# At work until told, so the release waits for them.
letter mira m2 "$(long THREE)"
letter tom t2 "$(long FOUR)"
sleep 10
# It comes only now: a ship takes releases by itself from the start.
[ "$MODE" = auto ] || api walk-ship POST /api/shared/settings/update '{"auto":false}' | tail -1
offer "$new" "$archive" "$(sha256sum "$www/$archive" | cut -d' ' -f1)"
api walk-ship POST /api/shared/settings/update '{"check":true}' | tail -1
point "the new release is offered" 'status | grep -q "\"available\":\"$new\""'
[ "$MODE" = auto ] || api walk-ship POST /api/shared/settings/update '{"install":true}' | tail -1
# Downloaded, unpacked and tried: then the ship says that it waits.
for _ in $(seq 40); do
  status | grep -q '"waiting":true' && break
  sleep 3
done
sleep 20
show
point "nothing restarts while the agents work" 'status | grep -q "\"waiting\":true" && [ "$(runs walk-ship /app/app-server)" -ge 1 ] && [ "$(runs walk-node /app/app-server)" -ge 1 ]'
docker exec walk-ship touch /tmp/enough
# Sent while the ship changes its version.
send mira m3 SIX || true
comes walk-ship
for _ in $(seq 40); do
  status 2>/dev/null | grep -q '^200' && break
  sleep 3
done
sleep 30
point "the computer stays while its agent works" '[ "$(runs walk-node /app/app-server)" -ge 1 ]'
send tom t3 SEVEN || true
docker exec walk-node touch /tmp/enough
comes walk-node
sleep 20
show
point "the ship and the computer run $new" 'takes walk-ship && takes walk-node'
point "what an agent left running goes on" '[ "${#left_before}" -gt 2 ] && [ "$(left walk-ship) $(left walk-node)" = "$left_before" ]'
point "nothing of the version before stays" '[ "$(docker exec walk-ship ps -eo args | grep -v "/versions/$new/" | grep -c "app-server")" -le 1 ]'
point "their cores came up anew" '[ "$(runs walk-ship "/versions/$new/dist/aicore/app-server")" -ge 1 ] && [ "$(runs walk-node "/versions/$new/dist/aicore/app-server")" -ge 1 ]'
point "a letter sent during the change is answered once" 'answered mira SIX && answered tom SEVEN && sleep 20 && once mira SIX && once tom SEVEN'
point "the long commands ran to their end, once" 'answered mira THREE && answered tom FOUR && once mira THREE && once tom FOUR'
data "after the update"
letter tom t4 FIVE
point "the computer answers a letter after the update" 'answered tom FIVE'
point "the agent keeps its talk" 'docker exec walk-node grep "done: FIVE" /data/stub.log | grep -qE " turns ([2-9]|[1-9][0-9]+) "'

if [ "$MODE" = window ]; then
  # A program that passes its self-check and then leaves before it is ready, with the real web files.
  made=$(mktemp -d)
  tar -xzf "$www/$archive" -C "$made"
  printf '#!/bin/sh\n[ "$1" = self-check ] && exit 0\necho stand: dies before ready >&2\nsleep 3\nexit 1\n' > "$made/app-server"
  chmod 755 "$made/app-server"
  for version in "$bad_sha" "$dies"; do
    broken=hornhoof-$version-linux-arm64.tar.gz
    tar -czf "$www/$broken" -C "$made" app-server dist
    chmod 644 "$www/$broken"
    sum=$(sha256sum "$www/$broken" | cut -d' ' -f1)
    [ "$version" != "$bad_sha" ] || sum=$(printf '0%.0s' $(seq 64))
    offer "$version" "$broken" "$sum"
    docker restart walk-ship >/dev/null
    up walk-ship
    sleep 5
    api walk-ship POST /api/shared/settings/update '{"install":true}' | tail -1
    sleep 90
    show
    if [ "$version" = "$bad_sha" ]; then
      point "a release whose file is not the one named is refused" 'status | grep -q "\"error\":\"update_integrity\""'
    else
      point "a release that dies is left and named unfit" 'status | grep -q "\"error\":\"update_failed\"" && record walk-ship | grep -q "\"unfit\":\"$dies\""'
    fi
    point "after $version the ship still runs $new" '[ "$(runs walk-ship "/versions/$new/app-server")" -ge 1 ]'
    data "after $version"
  done
fi
