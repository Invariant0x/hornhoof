# The update of a release, as the card in Settings does it: `walk.sh OLD_IMAGE OUT`, with NEW_FILES the folder
# `release.sh image` wrote and MODE `window` (the button) or `auto` (by itself). A ship and a joined computer on the
# published release take the new one while an agent works; then, in the window, two broken releases.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
: "${NEW_FILES:?}" "${MODE:?}"

read -r _ commit level new < "$NEW_FILES/linux-arm64.image"
bad_sha=${new%.*}.$((${new##*.} + 1))
dies=${new%.*}.$((${new##*.} + 2))
www=$(mktemp -d)
chmod 755 "$www"
# offer VERSION ARCHIVE SHA256: the release joins the list the ship asks for.
offer() {
  printf '{"version":"%s","commit":"%s","image":%s,"files":{"linux-arm64":{"name":"%s","size":%s,"sha256":"%s"}}}' \
    "$1" "$commit" "$level" "$2" "$(stat -c %s "$www/$2")" "$3" > "$www/release-$1.json"
  node -e 'const fs=require("fs"),[file,v,name]=process.argv.slice(1);const list=fs.existsSync(file)?JSON.parse(fs.readFileSync(file)):[];const url=(n)=>"http://releases:8000/"+n;list.push({tag_name:"v"+v,assets:[{name:"release.json",browser_download_url:url("release-"+v+".json")},{name,browser_download_url:url(name)}]});fs.writeFileSync(file,JSON.stringify(list))' "$www/list.json" "$1" "$2"
}
archive=hornhoof-$new-linux-arm64.tar.gz
cp "$NEW_FILES/$archive" "$www/"
chmod 644 "$www"/*
offer "$new" "$archive" "$(sha256sum "$www/$archive" | cut -d' ' -f1)"

releases=(-e HORNHOOF_RELEASES=http://releases:8000/list.json --restart unless-stopped)
STUB=(-v "$www:/www:ro" --network-alias releases)
SHIP=("${releases[@]}")
pair /stand/update/stub.mjs 600m "${releases[@]}"
SP=$(active walk-ship)
NP=$(active walk-node)
node=$(docker exec -i -e NP="$NP" walk-ship node --input-type=module - < "$WALKS/update/seed.mjs")

status() { api walk-ship GET /api/shared/settings/update | tail -1; }
# letter AGENT ID TEXT: mira sits on the ship, tom on the joined computer.
letter() {
  local binding='{"subscriptionId":"sub-stub","profileId":"'$SP'"}'
  [ "$1" != tom ] || binding='{"subscriptionId":"sub-node","profileId":"'$NP'","machineId":"'$node'"}'
  api walk-ship POST "/api/shared/inbox/$1/send" "{\"id\":\"$2\",\"text\":\"$3\",\"binding\":$binding}" | tail -1 | head -c 120
  echo
}
# answered AGENT LETTER: the letter is completed, at the latest in two minutes.
answered() {
  local until=$((SECONDS + 120))
  until [ "$(state "$1" "$2")" = completed ]; do
    [ $SECONDS -lt $until ] || { echo "$1 $2: $(state "$1" "$2")"; return 1; }
    sleep 3
  done
}
# runs CONTAINER PATH: the server of that path is what runs there.
runs() { docker exec "$1" sh -c 'for p in /proc/[0-9]*; do readlink $p/exe 2>/dev/null; done' | grep -c "$2"; }
record() { docker exec "$1" cat /var/lib/hornhoof-private/update/record.json 2>/dev/null; }
show() { for c in walk-ship walk-node; do echo "$c restarts=$(docker inspect "$c" -f '{{.RestartCount}}') record=$(record "$c")"; done; echo "status: $(status)"; }
data() {
  point "$1: the crew is there" 'api walk-ship GET /api/project | grep -q "\"name\":\"Mira\"" && api walk-ship GET /api/project | grep -q "\"name\":\"Tom\""'
  point "$1: every letter is answered" 'answered mira m1 && answered tom t1 && answered mira m2 && answered tom t2'
}
both_run() { [ "$(runs walk-ship "/versions/$1/app-server")" -ge 1 ] && [ "$(runs walk-node "/versions/$1/app-server")" -ge 1 ]; }

letter mira m1 "hello ship"
letter tom t1 "hello computer"
answered mira m1 || true
answered tom t1 || true
point "the new release is offered" 'status | grep -q "\"available\":\"$new\""'
letter mira m2 "SLOW hello"
letter tom t2 "SLOW hello"
sleep 5
if [ "$MODE" = auto ]; then
  api walk-ship POST /api/shared/settings/update '{"auto":true}' | tail -1
else
  api walk-ship POST /api/shared/settings/update '{"install":true}' | tail -1
fi
sleep 20
show
point "nothing restarts while the agents work" 'status | grep -q "\"waiting\":true" && [ "$(runs walk-ship /app/app-server)" -ge 1 ] && [ "$(runs walk-node /app/app-server)" -ge 1 ]'
for _ in $(seq 100); do
  both_run "$new" 2>/dev/null && status 2>/dev/null | grep -q '^200' && break
  sleep 3
done
sleep 20
show
point "the ship and the computer run $new" 'both_run "$new"'
data "after the update"
# One long turn for each slow letter: nothing was lost and nothing was paid for twice.
point "each slow letter got one turn" '[ "$(turns)" = 2 ]'
letter tom t3 "hello computer again"
point "the computer answers a letter after the update" 'answered tom t3'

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
    chmod 644 "$www"/*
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
