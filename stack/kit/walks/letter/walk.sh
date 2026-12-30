# The whole road of a letter: a new ship with no network but its own, its first agent on a Claude subscription, a
# letter of the captain in the chat, the agent's answer there and the screen on its terminal page. The provider is a
# stand-in. `bash stack/kit/walks/letter/walk.sh IMAGE [OUT]`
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
