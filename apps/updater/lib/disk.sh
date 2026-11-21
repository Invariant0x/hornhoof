# shellcheck shell=bash
# The updater's care of Docker's disk on this computer: it removes what of Hornhoof's share can come back, and only what is
# Hornhoof's by its repository or its label, never by a name. Builds of Hornhoof's images come back from the registry.
# Several servers' updaters may look after one computer, so nothing here rests on what one of them remembers: each takes
# what Docker says now, and Docker refuses to remove what a container uses.

# How often the updater looks after Docker's disk, in seconds, and when it last did.
DISK_EVERY=3600
DISK_LAST=0

# How many builds of each of Hornhoof's repositories stay however unused: the running one and the one before it, for the
# way back.
DISK_IMAGES_KEPT=2

# disk_gb <bytes>: the bytes in GB, with one decimal.
disk_gb() { awk -v b="$1" 'BEGIN { printf "%.1f GB", b / 1073741824 }'; }

# disk_used_images: the image of every container on this computer, running or stopped, one id a line.
disk_used_images() {
  local ids
  ids=$(docker ps -aq --no-trunc 2> /dev/null) || return 1
  [ -z "$ids" ] && return 0
  # shellcheck disable=SC2086 # one id a word
  docker inspect --format '{{.Image}}' $ids 2> /dev/null
}

# disk_images: removes the builds of Hornhoof's images, its app's, its node's and its updater's, that no container uses,
# beyond the newest DISK_IMAGES_KEPT of each repository, and says how much went. An image goes by its references in that
# repository alone, without force, so one a container started on meanwhile, or one someone gave a name of their own, stays.
# While this updater runs an update nothing goes, since its way back may need any of them.
disk_images() {
  local repo listed used id refs ref bytes removed=0 freed=0
  if [ -n "${SERVER_DIR:-}" ] && [ -f "$SERVER_DIR/backups/update.json" ]; then return 0; fi
  used=$(disk_used_images) || return 0
  for repo in "$IMAGE" "$NODE_IMAGE" "$UPDATER_IMAGE"; do
    listed=$(docker image ls --no-trunc --digests --format '{{.ID}} {{.Repository}}:{{.Tag}} {{.Repository}}@{{.Digest}}' "$repo" 2> /dev/null) || continue
    [ -n "$listed" ] || continue
    # shellcheck disable=SC2046 # one id a word
    for id in $(docker image inspect --format '{{.Created}} {{.Id}}' $(printf '%s\n' "$listed" | awk '{ print $1 }' | sort -u) 2> /dev/null |
      sort -r | awk -v keep="$DISK_IMAGES_KEPT" 'NR > keep { print $2 }'); do
      if printf '%s\n' "$used" | grep -qxF "$id"; then continue; fi
      bytes=$(docker image inspect --format '{{.Size}}' "$id" 2> /dev/null) || continue
      refs=$(printf '%s\n' "$listed" | awk -v id="$id" '$1 == id { print $2; print $3 }' | grep -v '<none>' | sort -u || true)
      for ref in $refs; do docker rmi "$ref" > /dev/null 2>&1 || printf 'Could not remove %s: Docker keeps it.\n' "$ref"; done
      if ! docker image inspect --format '{{.Id}}' "$id" > /dev/null 2>&1; then
        removed=$((removed + 1))
        freed=$((freed + bytes))
      fi
    done
  done
  [ "$removed" -eq 0 ] && return 0
  if [ "$removed" -eq 1 ]; then
    printf 'Removed 1 old image of Hornhoof, %s.\n' "$(disk_gb "$freed")"
  else
    printf 'Removed %s old images of Hornhoof, %s.\n' "$removed" "$(disk_gb "$freed")"
  fi
}

# disk_care: what the updater's loop runs each time round; it looks after Docker's disk once every DISK_EVERY seconds. A
# part that fails is said and leaves the others to go on.
disk_care() {
  local now
  now=$(date +%s)
  [ $((now - DISK_LAST)) -ge "$DISK_EVERY" ] || return 0
  DISK_LAST=$now
  disk_images || printf 'Could not look after the images of Hornhoof.\n'
}
