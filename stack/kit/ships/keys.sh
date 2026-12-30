#!/bin/bash
# The owner runs this, as LOAD_HOST=user@host keys.sh, to sign every load ship in: it asks for each key without showing it, an empty answer skips one.
# A key goes on by stdin only: it is in no argument, file or log. `printf` is the shell's own, so no process carries it.
set -eu +x
: "${LOAD_HOST:?set LOAD_HOST to the computer of the ships, as user@host}"
read -rs -p "GLM (Z.AI) key, empty to skip: " glm
echo
read -rs -p "OpenRouter key, empty to skip: " router
echo
model=
if [ -n "$router" ]; then read -r -p "OpenRouter model (as OpenRouter names it): " model; fi
printf '%s\n%s\n%s\n' "$glm" "$router" "$model" | node "$(dirname "$0")/living.mjs" keys
