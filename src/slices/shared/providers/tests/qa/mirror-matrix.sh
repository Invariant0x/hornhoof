#!/bin/sh
# F66: mirror matrix over the real CLIs. For each CLI named in qa.env it starts the CLI's own first
# screen in a clean HOME on a private tmux socket (no login, no model, no message), shows it through
# the same viewer the host uses, renders the viewer's stream in a second pane and compares both
# frames byte for byte after redaction. Also: resize 80x24 -> 120x40 -> 60x20 against the real
# window size, history, and revocation. Results: <out>/<cli>/{source,source.redacted,view}.txt,
# diff.txt (only when frames differ), summary.txt.
# Usage: . /tmp/keel-review-YSREvsRc/qa/f66-cli/qa.env; sh mirror-matrix.sh [cli]
set -eu
OUT=/tmp/keel-review-YSREvsRc/qa/f66/matrix
mkdir -p "$OUT"
cd "$(dirname "$0")/../../../../../src/app/server"
HORNHOOF_MATRIX_DIR="$OUT" HORNHOOF_MATRIX_ONLY="${1:-}" \
  CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$(pwd)/../../target-f66}" \
  cargo test -j2 --locked real_mirror_matrix -- --ignored --nocapture
for d in "$OUT"/*/; do echo "== $d"; cat "$d/summary.txt" 2>/dev/null; done
