"""Exercise a running mobile-smoke after Android's temporary accessibility service exits."""

import argparse
import json
import os
import subprocess
import time
import urllib.request
import xml.etree.ElementTree as ET


PACKAGE = "ai.worka.fission.mobile.smoke"
BUTTON = {"selector": {"kind": "semantic_identifier", "identifier": "mobile-smoke.increment"}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial", required=True, help="Emulator from adb devices")
    parser.add_argument(
        "--port", type=int, default=os.getenv("FISSION_TEST_CONTROL_PORT", "48761")
    )
    args = parser.parse_args()

    def adb(*command):
        return subprocess.check_output(
            ["adb", "-s", args.serial, *command], text=True, timeout=20
        ).strip()

    def live(cmd, status, **arguments):
        request = urllib.request.Request(
            f"http://127.0.0.1:{args.port}/cmd",
            data=json.dumps(dict(cmd=cmd, **arguments)).encode(),
            headers={"Content-Type": "application/json"},
        )
        with urllib.request.urlopen(request, timeout=10) as response:
            result = json.load(response)
        if result["status"] != status:
            raise SystemExit(f"{cmd} failed: {result}")
        return result

    def count():
        # Only the counter in this fixture is a standalone decimal.
        values = [item["text"] for item in live("GetText", "Text")["items"]]
        numbers = [int(value) for value in values if value.isdecimal()]
        if len(numbers) != 1:
            raise SystemExit(f"Expected a single visible counter, found {numbers}")
        return numbers[0]

    def require_disconnected():
        if adb("shell", "settings", "get", "secure", "accessibility_enabled") != "0":
            raise SystemExit("Use a test emulator with no persistent accessibility service")

    def inspect():
        # The dump service attaches, queries the app, then disconnects. Use a
        # PTY for the hierarchy so the test leaves no files on the device.
        raw = adb("shell", "-tt", "uiautomator", "dump", "/dev/tty")
        start = raw.find("<hierarchy")
        end = raw.find("</hierarchy>")
        if start < 0 or end < start:
            raise SystemExit("UI Automator did not return a hierarchy")
        root = ET.fromstring(raw[start : end + len("</hierarchy>")])
        nodes = [node for node in root.iter("node") if node.get("package") == PACKAGE]
        if not nodes:
            raise SystemExit("The foreground hierarchy is not mobile-smoke")
        require_disconnected()
        return nodes

    device_port = os.getenv("ANDROID_TEST_CONTROL_DEVICE_PORT", "48761")
    forward = [args.serial, f"tcp:{args.port}", f"tcp:{device_port}"]
    if forward not in [line.split() for line in adb("forward", "--list").splitlines()]:
        raise SystemExit("Expected the mobile-smoke test-control forwarding on this emulator")
    pid = adb("shell", "pidof", PACKAGE)
    require_disconnected()
    initial = count()
    inspect()

    # The first inspection can return only the host while AccessKit requests
    # its initial tree. Reattach after each change and require the new value
    # in the Android hierarchy, not just in Fission's own view of the app.
    for expected in (initial + 1, initial + 2):
        live("TapSelector", "Ok", query=BUTTON)
        deadline = time.monotonic() + 10
        while count() != expected:
            if time.monotonic() >= deadline:
                raise SystemExit(f"Counter did not reach {expected} after disconnect")
            time.sleep(0.1)
        nodes = inspect()
        if not any(str(expected) in (n.get("text"), n.get("content-desc")) for n in nodes):
            raise SystemExit(f"Android did not expose counter {expected} after reconnect")
        if adb("shell", "pidof", PACKAGE) != pid or count() != expected:
            raise SystemExit("The app restarted or lost state during accessibility inspection")
    print(f"Android accessibility reconnected twice; PID {pid}, counter {initial} → {expected}")


if __name__ == "__main__":
    main()
