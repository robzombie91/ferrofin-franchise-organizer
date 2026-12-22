#!/usr/bin/env bash
# Starts or stops the throwaway test server on 127.0.0.1 only.
#   dev/server.sh start|stop|restart
# RUN_DIR (default ~/run) holds the binary, data and logs. Nothing here is a real server.
set -euo pipefail
RUN_DIR="${RUN_DIR:-$HOME/run}"
BIN="${FERROFIN_BIN:-$(ls "$RUN_DIR"/dl/ferrofin-v1.6.0-*/ferrofin-server 2>/dev/null | head -n1 || true)}"
PORT="${PORT:-18096}"
PLUGIN_ID=d89ae449-6231-413b-b41c-3b68a8d851ca
PID="$RUN_DIR/server.pid"

stop() { [ -f "$PID" ] && kill "$(cat "$PID")" 2>/dev/null && while kill -0 "$(cat "$PID")" 2>/dev/null; do sleep 0.2; done; rm -f "$PID"; }
start() {
  mkdir -p "$RUN_DIR/data/plugins"
  # A clean environment: no HTTP proxy variables, so the plugin's loopback requests go direct.
  env -i PATH="$PATH" HOME="$HOME" ${WEB_DIR:+FERROFIN_WEB_DIR="$WEB_DIR"} ${EXTRA_ENV:-} \
    FERROFIN_ADMIN_PASSWORD=synthetic-admin FERROFIN_WASM_PRIVATE_HTTP_ALLOW="${ALLOW-$PLUGIN_ID}" \
    "$BIN" --data-dir "$RUN_DIR/data" --bind 127.0.0.1 --port "$PORT" >"$RUN_DIR/server.log" 2>&1 &
  echo $! >"$PID"
  for _ in $(seq 100); do curl -sf "http://127.0.0.1:$PORT/System/Info/Public" >/dev/null && { echo "up on $PORT"; return; }; sleep 0.2; done
  tail -20 "$RUN_DIR/server.log"; exit 1
}
case "${1:-}" in start) start ;; stop) stop || true ;; restart) stop || true; start ;; *) echo "usage: $0 start|stop|restart"; exit 2 ;; esac
