#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname "${BASH_SOURCE[0]}")" && pwd)
export FISSION_TEST_CONTROL_PORT="${FISSION_TEST_CONTROL_PORT:-48711}"

if (( $# > 1 )) || [[ $# == 1 && "${1:-}" != "--focus-input" ]]; then
  echo "Usage: $0 [--focus-input]" >&2
  exit 2
fi

"$SCRIPT_DIR/run-sim.sh"

python3 - <<'PY' "$FISSION_TEST_CONTROL_PORT" "$@"
import json
import sys
import time
import urllib.request

url = f"http://127.0.0.1:{sys.argv[1]}/cmd"


def command(cmd, **args):
    request = urllib.request.Request(
        url, data=json.dumps(dict(cmd=cmd, **args)).encode(),
        headers={"Content-Type": "application/json"},
    )
    with urllib.request.urlopen(request, timeout=5) as response:
        reply = json.load(response)
    if reply["status"] != ("Tree" if cmd == "GetTree" else "Ok"):
        raise SystemExit(f"Mobile smoke {cmd} failed: {reply}")
    return reply


def wait_visible(identifier, *, startup=False, **expected):
    deadline = time.monotonic() + (90 if startup else 10)
    reason = "not visible"
    while time.monotonic() < deadline:
        try:
            nodes = command("GetTree")["nodes"]
        except OSError as error:
            if not startup:
                raise
            reason = error
        else:
            reason = "not visible"
            for node in nodes:
                if node.get("identifier") != identifier:
                    continue
                bounds = node.get("visible_bounds")
                if not bounds or bounds["width"] <= 0 or bounds["height"] <= 0:
                    continue
                actual = {key: node.get(key) for key in expected}
                if actual == expected:
                    return bounds
                reason = f"expected {expected}, got {actual}"
        time.sleep(0.25)
    raise SystemExit(f"{identifier} on {url}: {reason}")


# GetTree only reads the last layout. Pump, capture and input can force a
# fresh frame, masking a lost startup redraw on UIKit.
bounds = wait_visible("mobile-smoke.startup.ready", startup=True)
print(f"Startup action and async logo check reached visible UI: {bounds}")

if "--focus-input" in sys.argv:
    field = "mobile-smoke.label"
    wait_visible(field, text_editable=True, focused=False)
    command("TapSelector", query={"selector": {"kind": "semantic_identifier", "identifier": field}})
    wait_visible(field, focused=True)
    command("TypeText", text="Hello")
    wait_visible(field, focused=True, value="Hello")
    print("The input accepted text after focus.")
PY
