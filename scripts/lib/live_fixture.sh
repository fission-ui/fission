#!/usr/bin/env bash
# Sourced by the manual desktop QA journeys. Never signal a process that
# happens to run the same binary or use a preferred port.
fixture_prepare() {
  local package=$1
  cd "$ROOT_DIR"
  cargo build --locked -p "$package"
  local target=${CARGO_TARGET_DIR:-"$ROOT_DIR/target"}
  FIXTURE_BIN="$target/debug/$package"
  FIXTURE_RUN=$(mktemp -d "$target/$package-qa.XXXXXXXX")
  SCREENSHOT_DIR=${FISSION_SCREENSHOT_DIR:-"$FIXTURE_RUN/screenshots"}
  mkdir -p "$SCREENSHOT_DIR"
  # Keep editor Save and the user's documents entirely separate.
  if [[ "$package" == fission-editor ]]; then
    TEST_DIR="$FIXTURE_RUN/workspace"
    mkdir -p "$TEST_DIR/src"
    cp tests/fixtures/editor/project.toml "$TEST_DIR/Cargo.toml"
    cp tests/fixtures/editor/sample_main.rs "$TEST_DIR/src/main.rs"
    python3 -c 'for i in range(100): print(f"// Line {i+1}: A test line to check scrolling")' > "$TEST_DIR/src/scroll_test.rs"
  fi
}

fixture_stop() {
  if [[ -n ${fixture_pid:-} ]]; then
    if jobs -pr | grep -Fxq "$fixture_pid"; then
      kill "$fixture_pid" 2>/dev/null || true
    fi
    wait "$fixture_pid" 2>/dev/null || true
    fixture_pid=
  fi
}

fixture_launch() {
  CONTROL_PORT=$(python3 -c 'import os, socket
with socket.socket() as sock:
    sock.bind(("127.0.0.1", int(os.environ.get("FISSION_TEST_CONTROL_PORT", "0"))))
    print(sock.getsockname()[1])')
  local log="$FIXTURE_RUN/app.log"
  FISSION_TEST_CONTROL_PORT="$CONTROL_PORT" FISSION_BACKGROUND_TEST=1 \
    "$FIXTURE_BIN" "$@" > "$log" 2>&1 &
  fixture_pid=$!
  trap fixture_stop EXIT
  for _ in {1..100}; do
    kill -0 "$fixture_pid" 2>/dev/null || break
    if grep -Fqx "[fission-test-control] listening on port $CONTROL_PORT" "$log" &&
       curl -fsS --max-time 2 "http://127.0.0.1:$CONTROL_PORT/health" >/dev/null; then
      echo "Fixture ready on $CONTROL_PORT. Log: $log"
      return 0
    fi
    sleep 0.2
  done
  echo "Fixture did not bind its control port; see $log" >&2
  return 1
}

cmd() {
  kill -0 "$fixture_pid"
  curl -fsS --max-time 15 -X POST "http://127.0.0.1:$CONTROL_PORT/cmd" \
    -H "Content-Type: application/json" -d "$1"
}

shot() {
  local path="$SCREENSHOT_DIR/$1.png"
  cmd "$(python3 -c 'import json,sys; print(json.dumps({"cmd": "Screenshot","path":sys.argv[1]}))' "$path")"
  test -s "$path"
  echo "  Screenshot: $path"
}
