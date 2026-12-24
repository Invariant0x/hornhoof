#!/bin/sh
# Run manually only after changing a model recipe.
set -eu
cd "$(dirname "$0")/../../.."
out="$PWD/target/keel"
assets="$PWD/src/slices/directions/ship/flight/ui/web/assets/models"
generator="$PWD/stack/art/keel"
blender="${BLENDER:-blender}"
if [ -z "${BLENDER:-}" ] && [ -x "/Applications/Blender.app/Contents/MacOS/Blender" ]; then
  blender="/Applications/Blender.app/Contents/MacOS/Blender"
fi
unset SURVEY SIMPLE ATLAS KEEL_PASS
export KEEL_THREADS="${KEEL_THREADS:-3}"
export KEEL_TILE="${KEEL_TILE:-960}"
export RESUME="${RESUME:-1}"
mkdir -p "$out"
"$blender" -b --factory-startup --python-exit-code 1 -P "$generator/build.py" -- "$out/core" 4096 16
"$blender" -b --factory-startup --python-exit-code 1 -P "$generator/build.py" -- "$out/wing" 4096 16 --extension
"$blender" -b --factory-startup --python-exit-code 1 -P "$generator/audit.py" -- "$out/core/keel.glb" "$out/wing/keel.glb"
"$blender" -b --factory-startup --python-exit-code 1 -P "$generator/patina.py"
"$blender" -b --factory-startup --python-exit-code 1 -P "$generator/plating.py"
"$blender" -b --factory-startup --python-exit-code 1 --python-expr "import sys;sys.path.insert(0,sys.argv[-1])" -P "$generator/finishes.py" -- "$generator"
node "$PWD/stack/art/keel/bake-floor.mjs" "$PWD/src/slices/directions/ship/flight/ui/web/bridge/plan.json" "$out/core/keel.glb" "$out/wing/keel.glb"
for name in core wing; do
  npx --yes --package=gltfpack@0.25.0 gltfpack -i "$out/$name/keel.glb" -o "$out/$name/packed.glb" \
    -cc -kn -kv -km -vp 16 -vt 16 -vn 10 -vc 8
done
cp "$out/core/packed.glb" "$assets/keel.glb"
cp "$out/wing/packed.glb" "$assets/expansion.glb"
node "$generator/furnishings.mjs" "$out" "$assets"


# Optional card renders use the same packed assets as the game.
if [ "${RENDER_CATALOGUE:-0}" = "1" ]; then node "$generator/catalogue.mjs"; fi
