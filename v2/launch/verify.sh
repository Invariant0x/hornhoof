#!/usr/bin/env bash
# Run source checks everywhere. Candidate checks need a built release on a QA Docker engine.
set -euo pipefail
cd "$(dirname "$0")"

case "${1:-source}" in
  source)
    node --import tsx prepare-worlds.mjs
    node --test ./*.test.mjs
    go test -count=1 -race ./...
    go vet ./...
    ;;
  candidate)
    : "${HORNHOOF_TEST_RELEASE_DIR:?Set the absolute path to the built release}"
    : "${HORNHOOF_TEST_MANAGER:?Set the absolute path to its native manager}"
    : "${HORNHOOF_TEST_IMAGE:?Load the matching release image on the QA engine}"
    : "${HORNHOOF_IMAGE_PINS:?Set both image digests from install.sh}"
    bash -n "$HORNHOOF_TEST_RELEASE_DIR/install.sh"
    grep -Fq "HORNHOOF_IMAGE_PINS='$HORNHOOF_IMAGE_PINS'" "$HORNHOOF_TEST_RELEASE_DIR/install.sh"
    docker image inspect "$HORNHOOF_TEST_IMAGE" >/dev/null
    ../../node_modules/.bin/playwright test -c playwright.config.cjs
    go test -count=1 -race ./manager
    ;;
  *) echo 'Usage: verify.sh [source|candidate]' >&2; exit 2 ;;
esac
