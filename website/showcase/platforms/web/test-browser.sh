#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)
cd "$ROOT"
FISSION_WEB_TEST_CONTROL=1 FISSION_WEB_PROFILE="${FISSION_WEB_PROFILE:-dev}" ./scripts/build_website_showcase_app.sh
mkdir -p "${CARGO_TARGET_DIR:-target}"
LOG=$(mktemp "${CARGO_TARGET_DIR:-target}/showcase-http.XXXXXXXX")
python3 scripts/serve_website_qa.py --directory website/generated-assets --port "${FISSION_WEB_PORT:-0}" >"$LOG" 2>&1 &
SERVER_PID=$!
trap 'kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true' EXIT
for _ in {1..100}; do
  if grep -q '^Website QA: ' "$LOG"; then
    URL=$(awk '/^Website QA: / {print $3; exit}' "$LOG")
    FISSION_SHOWCASE_WEB_URL="${URL}showcase-app/" cargo test --locked -p example-showcase --test web_live -- --ignored --test-threads=1
    exit 0
  fi
  kill -0 "$SERVER_PID" 2>/dev/null || break
  sleep 0.1
done
cat "$LOG" >&2
exit 1
