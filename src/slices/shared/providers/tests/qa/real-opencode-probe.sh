#!/bin/sh
# F66: the real OpenCode in a clean profile on a private tmux socket: `serve` and the native
# `attach` TUI come up and draw a screen. No login, no model, no network, no default tmux server.
# Usage: . qa.env; sh real-opencode-probe.sh
set -eu
: "${HORNHOOF_OPENCODE_BIN:?source qa.env first}"
P=$(mktemp -d /tmp/keel-review-YSREvsRc/qa/f66/oc-probe.XXXXXX)
trap 'tmux -S "$P/t.sock" kill-server 2>/dev/null || true; kill "$SERVE" 2>/dev/null || true; rm -rf "$P"' EXIT
mkdir -p "$P/h" "$P/w"
PORT=$(python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1])')
E="HOME=$P/h XDG_CONFIG_HOME=$P/h XDG_DATA_HOME=$P/h XDG_CACHE_HOME=$P/h XDG_STATE_HOME=$P/h PATH=/usr/bin:/bin TERM=xterm-256color LANG=C.UTF-8 OPENCODE_DISABLE_MODELS_FETCH=1 OPENCODE_DISABLE_AUTOUPDATE=1 OPENCODE_DISABLE_DEFAULT_PLUGINS=1 OPENCODE_DISABLE_LSP_DOWNLOAD=1 npm_config_offline=true"
(cd "$P/w" && env -i $E "$HORNHOOF_OPENCODE_BIN" serve --hostname 127.0.0.1 --port "$PORT" >/dev/null 2>&1) &
SERVE=$!
sleep 4
printf 'default-shell /bin/false\nhistory-limit 10000\ndefault-terminal xterm-256color\n' > "$P/tmux.conf"
(cd "$P/w" && env -i $E tmux -u -S "$P/t.sock" -f "$P/tmux.conf" new-session -d -s orchestrator -x 120 -y 36 "$HORNHOOF_OPENCODE_BIN" attach "http://127.0.0.1:$PORT")
sleep 6
tmux -S "$P/t.sock" capture-pane -p -t orchestrator
