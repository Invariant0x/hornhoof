# The whole road of a letter: a new ship with no network but its own, its first agent on a Claude subscription, a
# letter of the captain in the chat, the agent's answer there and the screen on its terminal page. The provider is a
# stand-in. `bash stack/kit/walks/letter/walk.sh IMAGE [OUT]`
# Then the game mode is turned off and on. WORLD_ARCHIVE, the archive of the image's world (world.json), adds go_aboard.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
# The image carries no Claude: the stand adds the released one, and only the sign-in is played (claude.sh).
docker build -q -t "walk-letter-image" --build-arg IMAGE="$IMG" -f "$WALKS/letter/stand.Dockerfile" \
  --build-context pins="$WALKS/.." "$WALKS/letter" >/dev/null
IMG=walk-letter-image
docker network rm "$NET" >/dev/null
docker network create --internal "$NET" >/dev/null
run walk-letter 2g
docker exec -d walk-letter sh -c 'node /stand/letter/provider.mjs >>/data/stub.log 2>&1'
docker exec -i walk-letter node --input-type=module - < "$WALKS/letter/steps.mjs"

# The world comes as the server's own download would leave it: unpacked beside its place, then moved there.
world=
if [ -n "${WORLD_ARCHIVE:-}" ]; then
  world=1
  version=$(node -p 'require(process.argv[1]).version' "$WALKS/../../../src/platform/server/src/world.json")
  docker exec -i walk-letter sh -c "d=/var/lib/hornhoof-private/update/world; mkdir -p \$d/walk && tar -xzf - -C \$d/walk && mv \$d/walk \$d/$version" < "$WORLD_ARCHIVE"
fi
game() { docker exec -i -e PHASE="$1" -e WORLD="$world" walk-letter node --input-type=module - < "$WALKS/letter/game.mjs"; }
game on
game off
docker restart walk-letter >/dev/null
for _ in $(seq 240); do
  docker exec walk-letter node -e 'fetch("http://127.0.0.1:8080/").then(()=>process.exit(0),()=>process.exit(1))' && break
  sleep 1
done
docker exec -d walk-letter sh -c 'node /stand/letter/provider.mjs >>/data/stub.log 2>&1'
game again
# Only the core itself tells whether it takes the description of every tool.
point "the core takes every tool of the ship" '! docker logs walk-letter 2>&1 | grep "does not take the tool"'
