# The address of a new ship, whose own TLS ends it, against Let's Encrypt's STAGING: `walk.sh IMAGE [OUT]`. Run by a
# check/image-link* branch, which builds the image to ask staging: the product has no switch. It takes one real name at
# hornhoof.org and gives it back.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
# The image itself is asked: what is not built to ask staging orders nothing.
docker run --rm --network none --entrypoint node "$IMG" \
  -e 'process.exit(require("fs").readFileSync("/app/app-server").includes("acme-staging-v02")?0:1)' ||
  { echo "FAIL this image does not ask the staging authority: nothing is ordered"; exit 1; }
ROOTS="$WALKS/link/staging-roots.crt"

# This walk reaches hornhoof.org: its registry and its relay.
open=()
for ((i = 0; i < ${#CLOSED[@]}; i += 2)); do
  case ${CLOSED[i + 1]} in hornhoof.org[:=]*) ;; *) open+=("${CLOSED[i]}" "${CLOSED[i + 1]}") ;; esac
done
CLOSED=("${open[@]}")
trap 'docker exec -i walk-ship node --input-type=module - < "$WALKS/link/release.mjs" || echo "FAIL the name was not given back"; down' EXIT

run walk-ship 1g -e HORNHOOF_FRPC_PATH=/usr/local/bin/frpc -e "HORNHOOF_LINK_WRAP_KEY=$(openssl rand -base64 32)"
api walk-ship POST /api/shared/membership/setup '{"name":"Stand","email":"stand@example.com","password":"stand-password"}'
point "a new ship has no address" 'api walk-ship GET /api/shared/public-link | grep -q "\"taken\":false"'

asked=$SECONDS
url=
for _ in $(seq 30); do
  url=$(api walk-ship POST /api/shared/public-link/restore '{}' | grep -o 'https://[a-z0-9-]*\.hornhoof\.org' || true)
  [ -z "$url" ] || break
  sleep 3
done
[ -n "$url" ] || { echo "FAIL no address was taken"; exit 1; }
host=${url#https://}
# Waits until the address answers over TLS with a staging certificate.
opens() {
  for _ in $(seq 90); do
    ! curl -sf -m 2 -o /dev/null --cacert "$ROOTS" "$url/" || return 0
    sleep 1
  done
  return 1
}
# shown [x509 options]: the certificate answering at the address.
shown() { echo | timeout 3 openssl s_client -connect "$host:443" -servername "$host" 2>/dev/null | openssl x509 "$@"; }
fingerprint() { shown -outform der | sha256sum | cut -d' ' -f1; }
held() { docker logs walk-ship 2>&1 | grep -c "certificate for $host, SHA-256 $1"; }

point "the address opens with a certificate" opens
echo "the address opened $((SECONDS - asked)) s after it was asked for"
sum=$(fingerprint || true)
point "it is a staging certificate, not the relay's" 'shown -noout -issuer | grep -q STAGING'
point "it is the one the ship holds" '[ "$(held "$sum")" = 1 ]'
point "an address without https is sent to https" '[ "$(curl -s -o /dev/null -w "%{http_code}" "http://$host/")" = 308 ]'
point "the address asks not to be listed" 'curl -sf -I --cacert "$ROOTS" "$url/" | grep -qi "^x-robots-tag: noindex"'
docker restart walk-ship >/dev/null
up walk-ship
point "after a restart the same certificate, not ordered again" 'opens && [ "$(fingerprint)" = "$sum" ] && [ "$(held "")" = 1 ]'
