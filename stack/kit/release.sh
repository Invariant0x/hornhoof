#!/bin/bash
# A version every Hornhoof takes by itself: the server and the web files of a ready image of each architecture.
# Usage: bash stack/kit/release.sh publish COMMIT   sends the source to GitHub, which builds it; only by the owner's word
#        bash stack/kit/release.sh check COMMIT NAME   sends it to check/NAME, where GitHub runs the checks
#        (github-check.yml). Both search what they send first: the repository is public.
#        `publish` asks first for the two releases a ship takes beside its version, prereleases of the same repository:
#        the 3D world of world.json, tag world-<version>, and the core of stack/kit/core.json, tag aicore-v<version>.
#        bash stack/kit/release.sh image IMAGE     on the machine that runs the image: checks it and writes the
#        archive of its architecture, and what the image is (linux-<arch>.image)
#        bash stack/kit/release.sh kits            checks the six kits (target/kit/channel, or KIT_CHANNEL), for ships
#        that lack them, against both images and writes release.json; runs no image
#        bash stack/kit/release.sh draft           puts those files on GitHub as a draft
#        bash stack/kit/release.sh world FOLDER    on a Mac: the 3D world in FOLDER as the archive of its own release
#        world-<version>, and the line for world.json. Publishes nothing.
# GitHub runs image, kits and draft (github-release.yml). The files are in target/release-files, or RELEASE_OUT.
# The images name the commit they were built from, and the version is the one of Cargo.toml in that commit.
set -euo pipefail
# The public repository of Hornhoof, the same as the page "About" names.
repo=Invariant0x/hornhoof
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
die() { echo "$*" >&2; exit 1; }
# A field of release.json: its line is written below by this script.
told() { sed -nE "s/^  \"$1\": \"?([^\",]+)\"?,$/\1/p" "$out/release.json"; }
sha() { shasum -a 256 "$1" | awk '{print $1}'; }
out=${RELEASE_OUT:-$root/target/release-files}

# The repository is public. Nothing with a key in it is sent, nor with a word of the owner's own: a name, an address, a
# machine, another project. Those words stay out of the source, one pattern a line, in hornhoof-private-words of the
# repository's .git; without the list nothing is sent. A name in a line of copyright is its author's signature.
clean_of_secrets() {
  local tree=$1 words keys found words_found names
  words="$(git rev-parse --git-common-dir)/hornhoof-private-words"
  [ -s "$words" ] || die "No list of private words: $words. Nothing is sent."
  keys='(sk-ant-|sk-or-v1-|sk-proj-)[A-Za-z0-9_-]{60,}|ghp_[A-Za-z0-9]{36}|xox[bp]-[0-9]{10,}|[0-9]{6,}:AA[A-Za-z0-9_-]{33}|-----BEGIN [A-Z ]*PRIVATE KEY-----'
  # A real key of a model's provider is longer than 60 signs; the made-up ones of the tests are shorter.
  # git grep and grep answer 1 when they find nothing, and more when they could not search.
  words_found=$(git grep -IniE -f "$words" "$tree") || [ $? -eq 1 ] || die "The search for private words failed."
  found=$(git grep -InE -e "$keys" "$tree") || [ $? -eq 1 ] || die "The search for keys failed."
  names=$(git ls-tree -r --name-only "$tree" | grep -iE -f "$words") || [ $? -eq 1 ] || die "The search of names failed."
  # Only a word is forgiven in a line of copyright, never a key.
  words_found=$(grep -vF 'Copyright (c)' <<<"$words_found") || [ $? -eq 1 ]
  found=$(printf '%s\n%s\n' "$found" "$words_found" | grep . | cut -d: -f2,3) || [ $? -eq 1 ]
  [ -n "$found$names" ] || return 0
  die "Nothing is sent. Private words or keys at:"$'\n'"$found"$'\n'"$names"
}

# The commit GitHub gets: the source of $asked without the project's records, with the licence and the workflow
# whose blob is $2 as .github/workflows/$1, without a parent and by the owner's public account, dated $3. Its subject is $4.
cleaned() {
  # A command substitution does not inherit it, and a step that failed must not be followed by a send.
  set -e
  local scratch place tree
  scratch=$(mktemp -d)
  export GIT_INDEX_FILE="$scratch/index"
  git read-tree "$asked"
  # Of decisions/ only what the checks of the canon read stays; of the web app's proof only its place.
  git ls-files -z decisions ':!decisions/canon-for-projects.md' ':!decisions/p4-finite-iterations.md' | git update-index --force-remove -z --stdin
  # The canon takes no empty file, and canon-for-projects.md links to this one.
  place=$(printf '# Hornhoof verification\n\nThe verification log is not part of the public repository.\n' | git hash-object -w --stdin)
  git update-index --add --cacheinfo "100644,$place,decisions/app-web/verification.md"
  git update-index --add --cacheinfo "100644,$2,.github/workflows/$1" \
    --cacheinfo "100644,$(git rev-parse "$asked:stack/kit/LICENSE"),LICENSE"
  tree=$(git write-tree)
  rm -rf -- "$scratch"
  unset GIT_INDEX_FILE
  clean_of_secrets "$tree"
  # The owner of the public repository, under the address GitHub gives the account.
  local name=${repo%%/*}
  local email=117004236+$name@users.noreply.github.com
  GIT_AUTHOR_NAME=$name GIT_AUTHOR_EMAIL=$email GIT_AUTHOR_DATE="$3" \
    GIT_COMMITTER_NAME=$name GIT_COMMITTER_EMAIL=$email GIT_COMMITTER_DATE="$3" \
    git commit-tree "$tree" -m "$4"
}

# The archive is public as the source is. Without the notes of the 3D team, and with no user of this computer in it.
if [ "${1-}" = world ] && [ "$#" -eq 2 ]; then
  words="$(git -C "$root" rev-parse --path-format=absolute --git-common-dir)/hornhoof-private-words"
  [ -s "$words" ] || die "No list of private words: $words. Nothing is packed."
  version=$(sed -nE 's/^ *"version": "([0-9a-f]+)",?$/\1/p' "$2/app/version.json")
  [ -n "$version" ] || die "No version in $2/app/version.json."
  found=$(cd "$2" && { grep -rliIE -f "$words" host.mjs app LICENSES.txt || [ $? -eq 1 ]; } &&
    find app -name '*.gz' -exec sh -c 'gzip -dc "$1" | grep -qiE -f "$2" && echo "$1"; true' _ {} "$words" \;)
  [ -z "$found" ] || die "Nothing is packed. Private words in:"$'\n'"$found"
  mkdir -p "$out"
  made="$out/hornhoof-world-$version.tar.gz"
  COPYFILE_DISABLE=1 tar --no-xattrs --uid 0 --gid 0 --uname root --gname root --exclude .DS_Store \
    -C "$2" -czf "$made" host.mjs app LICENSES.txt
  echo "$made"
  printf '{"version":"%s","size":%s,"sha256":"%s"}\n' "$version" "$(wc -c < "$made" | tr -d ' ')" "$(sha "$made")"
  exit
fi

# GitHub builds a release from the cleaned commit of COMMIT on release/v<version>.
if [ "${1-}" = publish ]; then
  [ "$#" -eq 2 ] || die "Usage: release.sh publish COMMIT"
  cd "$root"
  asked=$(git rev-parse --verify "$2^{commit}")
  version=$(git show "$asked:Cargo.toml" | sed -nE 's/^version = "([0-9]+\.[0-9]+\.[0-9]+)"$/\1/p')
  # Releases begin with 2.0.0: an older number would read as a step back to every Hornhoof.
  [[ "$version" =~ ^([2-9]|[1-9][0-9]+)\. ]] || die "Version $version is below 2.0.0."
  # Without them a ship has no bridge, or is not built: each is there with the sum that this commit names.
  node -e 'const [world, core] = process.argv.slice(1).map((file) => JSON.parse(file));
    console.log(`world-${world.version} ${world.sha256}`);
    for (const system of ["linux-arm64", "linux-x64"]) console.log(`${core.tag} ${core.assets[system].sha256}`);' \
    "$(git show "$asked:src/platform/server/src/world.json")" "$(git show "$asked:stack/kit/core.json")" |
    while read -r tag sum; do
      # Read every digest. An early grep exit can give gh SIGPIPE under pipefail.
      gh api "repos/$repo/releases/tags/$tag" --jq '.assets[].digest' 2>/dev/null | grep -Fx "sha256:$sum" >/dev/null ||
        die "The release $tag of $repo has no file with the sum $sum."
    done
  # Its date is that of the source's commit, so that a repeat after a break makes the same commit and its push is taken.
  commit=$(cleaned release.yml "$(git rev-parse "$asked:stack/kit/github-release.yml")" \
    "@$(git show -s --format=%ct "$asked") +0000" "Hornhoof $version")
  git push "https://github.com/$repo.git" "$commit:refs/heads/release/v$version"
  exit
fi

# The same for the checks, on a branch that the next check of the name overwrites. The workflow is the one beside
# this script, so a branch made before it is checked too; the date is now, so the same source runs again.
if [ "${1-}" = check ]; then
  [ "$#" -eq 3 ] || die "Usage: release.sh check COMMIT NAME"
  cd "$root"
  asked=$(git rev-parse --verify "$2^{commit}")
  commit=$(cleaned check.yml "$(git hash-object -w "$root/stack/kit/github-check.yml")" "@$(date +%s) +0000" "Hornhoof check")
  git push --force "https://github.com/$repo.git" "$commit:refs/heads/check/$3"
  echo "$commit"
  exit
fi

# The files of release.sh kits as a draft, never "latest": a person publishes it.
if [ "${1-}" = draft ]; then
  [ -s "$out/release.json" ] || die "No release.json in $out."
  version=$(told version) built=$(told commit)
  made=("$out/release.json" "$out"/hornhoof-"$version"-*)
  # A draft may hold what a run broken off left: it is filled.
  case $(gh release view "v$version" --repo "$repo" --json isDraft --jq .isDraft 2>/dev/null || true) in
    "") gh release create "v$version" --repo "$repo" --target "$built" --draft --latest=false \
          --title "Hornhoof $version" \
          --notes "$(sed -n '/^## Installation$/,/^## Working/{/^## Working/!p;}' "$root/README.md" | sed "s/<version>/$version/g")" "${made[@]}" ;;
    true) gh release edit "v$version" --repo "$repo" --target "$built" >/dev/null
          gh release upload "v$version" --repo "$repo" --clobber "${made[@]}" ;;
    *) die "v$version is published already." ;;
  esac
  exit
fi

if [ "${1-}" = image ]; then
  [ "$#" -eq 2 ] || die "Usage: release.sh image IMAGE"
  image=$2
  mkdir -p "$out"
  built=$(docker image inspect --format '{{index .Config.Labels "app.hornhoof.commit"}}' "$image")
  [[ "$built" =~ ^[0-9a-f]{40}$ ]] || die "$image does not name its commit: build it with --build-arg HORNHOOF_COMMIT=."
  number=$(docker image inspect --format '{{range .Config.Env}}{{println .}}{{end}}' "$image" | sed -nE 's/^HORNHOOF_IMAGE=([0-9]+)$/\1/p')
  [ -n "$number" ] || die "$image has no HORNHOOF_IMAGE."
  version=$(git -C "$root" show "$built:Cargo.toml" | sed -nE 's/^version = "([0-9]+\.[0-9]+\.[0-9]+)"$/\1/p')
  [ -n "$version" ] || die "No version in Cargo.toml of $built."
  arch=$(docker image inspect --format '{{.Architecture}}' "$image")
  case "$arch" in arm64|amd64) ;; *) die "$image is for $arch." ;; esac
  # A kit carries the whole image, and Claude Code and Antigravity are their publishers' closed programs. As
  # root: folders of the image that its own user cannot read would fail the search.
  closed=$(docker run --rm --platform "linux/$arch" --network none --user 0 --entrypoint find "$image" \
    / -xdev -type f \( -name claude -o -name antigravity \) -print)
  [ -z "$closed" ] || die "$image holds other people's closed programs: $(echo $closed). Nothing of it is published."
  id=$(docker image inspect --format '{{.Id}}' "$image")
  # Packed inside the image: nothing of this computer (its users, its extended attributes) gets into the archive.
  docker run --rm --platform "linux/$arch" --network none --entrypoint tar "$image" \
    -C /app --owner=0 --group=0 --numeric-owner --exclude=dist/kits -cz app-server dist > "$out/hornhoof-$version-linux-$arch.tar.gz"
  echo "$id $built $number $version" > "$out/linux-$arch.image"
  exit
fi

[ "${1-}" = kits ] && [ "$#" -eq 1 ] || die "Usage: release.sh publish COMMIT | check COMMIT NAME | image IMAGE | kits | draft | world FOLDER"
rm -f "$out"/release.json "$out"/hornhoof-*-{macos,windows}-* "$out"/hornhoof-*-linux-*.{zip,sh}
files="" ids=" " commit=""
for arch in arm64 amd64; do
  [ -f "$out/linux-$arch.image" ] || die "No image of $arch: run release.sh image on it."
  read -r id built number made < "$out/linux-$arch.image"
  [ -z "$commit" ] || [ "$commit $level" = "$built $number" ] || die "The images are of different commits."
  commit=$built level=$number version=$made
  ids="$ids$arch:$id "
  name="hornhoof-$version-linux-$arch.tar.gz"
  files="$files${files:+,}
    \"linux-$arch\": {\"name\": \"$name\", \"size\": $(wc -c < "$out/$name" | tr -d ' '), \"sha256\": \"$(sha "$out/$name")\"}"
done
# The kits: two files of each system, as channel.sh made them.
# All six or none: a ship of any system finds its kit in the release, and a kit left from another build does not pass.
for platform in macos-arm64 macos-amd64 linux-arm64 linux-amd64 windows-amd64 windows-arm64; do
  folder=${KIT_CHANNEL:-$root/target/kit/channel}/kits/$platform
  zip=$folder/hornhoof.zip
  [ -f "$zip" ] || die "No kit of $platform: a release has all six."
  unzip -Z1 "$zip" | grep -x -F "HornhoofTrading-$version-$platform/manifest.json" >/dev/null ||
    die "The kit of $platform is not of version $version."
  id=$(unzip -p "$zip" '*/manifest.json' | sed -nE 's/^[[:space:]]*"image_id"[[:space:]]*:[[:space:]]*"(sha256:[0-9a-f]{64})".*/\1/p')
  [[ "$ids" = *" ${platform##*-}:$id "* ]] || die "The kit of $platform is not built from these images."
  installer=hornhoof.sh
  [ "${platform%-*}" != windows ] || installer=hornhoof.ps1
  cp "$zip" "$out/hornhoof-$version-$platform.zip"
  cp "$folder/$installer" "$out/hornhoof-$version-$platform.${installer##*.}"
  echo "Kit: $platform"
done
# A ship brings the 3D world of the next version before it moves to it.
world=$(cat "$root/src/platform/server/src/world.json")
printf '{\n  "version": "%s",\n  "commit": "%s",\n  "image": %s,\n  "world": %s,\n  "files": {%s\n  }\n}\n' \
  "$version" "$commit" "$level" "$world" "$files" > "$out/release.json"
cat "$out/release.json"
