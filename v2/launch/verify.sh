#!/usr/bin/env bash
# Run source checks everywhere. Candidate checks need a built release on a QA Docker engine.
set -euo pipefail
cd "$(dirname "$0")"

case "${1:-source}" in
  source)
    unset HORNHOOF_TEST_MANAGER HORNHOOF_TEST_IMAGE HORNHOOF_TEST_RELEASE_DIR HORNHOOF_TEST_PLAN_LOGIN
    node --import tsx prepare-worlds.mjs
    ../../node_modules/.bin/tsc -p tsconfig.json
    ../../node_modules/.bin/eslint --max-warnings 0 'workspace/**/*.{ts,tsx}'
    node --test ./*.test.mjs
    if command -v pwsh >/dev/null; then
      pwsh -NoProfile -NonInteractive -File ./install.test.ps1
    else
      echo "SKIP Windows argument dispatch (pwsh unavailable)"
    fi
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
    # Project deletion reclaims unreferenced images. Keep this candidate through rollback checks.
    holder=$(docker create --pull=never "$HORNHOOF_TEST_IMAGE")
    trap 'docker rm -v "$holder" >/dev/null' EXIT
    ../../node_modules/.bin/playwright test -c playwright.config.cjs
    go test -count=1 -race ./manager
    ;;
  *) echo 'Usage: verify.sh [source|candidate]' >&2; exit 2 ;;
esac
