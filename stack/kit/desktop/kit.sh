#!/bin/bash
# The released kit of one platform with this commit's launcher and start script in it, published as channel.sh publishes a kit: what
# walk.mjs installs. The image is the release's own, so the launcher is built with the release's version.
# Usage: bash stack/kit/desktop/kit.sh PLATFORM RELEASE_ZIP LAUNCHER CHANNEL
set -euo pipefail
[ "$#" -eq 4 ] || { echo "Usage: kit.sh PLATFORM RELEASE_ZIP LAUNCHER CHANNEL" >&2; exit 2; }
platform=$1 zip=$2 launcher=$3 channel=$4
work=kit-work
rm -rf "$work" && mkdir "$work"
# Git Bash on Windows has no unzip and no zip, and keeps shasum aside.
PATH=$PATH:/usr/bin/core_perl
if command -v unzip > /dev/null; then
  unzip -q "$zip" -d "$work"
else
  7z x -bso0 -bsp0 -o"$work" "$zip"
fi
rm "$zip"
top=$(ls "$work")
exe=""
case $platform in windows-*) exe=.exe ;; esac
cp "$launcher" "$work/$top/bin/hornhoof-launcher$exe"
chmod 755 "$work/$top/bin/hornhoof-launcher$exe"
[ -n "$exe" ] || cp stack/kit/launch.bash "$work/$top/launch.bash"
node -e '
  const fs = require("node:fs"), crypto = require("node:crypto");
  const [file, launcher] = process.argv.slice(1);
  const manifest = JSON.parse(fs.readFileSync(file, "utf8"));
  manifest.launcher_sha256 = crypto.createHash("sha256").update(fs.readFileSync(launcher)).digest("hex");
  fs.writeFileSync(file, JSON.stringify(manifest, null, 2) + "\n");
' "$work/$top/manifest.json" "$work/$top/bin/hornhoof-launcher$exe"
# The image in it is compressed already.
if command -v zip > /dev/null; then
  (cd "$work" && zip -q -r -1 ../kit.zip "$top")
else
  (cd "$work" && 7z a -tzip -mx=1 -bso0 -bsp0 ../kit.zip "$top")
fi
rm -rf "$work"
sha=$(shasum -a 256 kit.zip | awk '{print $1}')
KIT_PLATFORM=$platform bash stack/kit/channel.sh kit.zip "$sha" "$channel"
rm kit.zip
