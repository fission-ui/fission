#!/usr/bin/env python3
"""Capture documentation and README screenshots of the example apps.

Builds each example, launches it with live test control, sets a fixed window size,
performs any setup the shot needs, and writes a PNG to website/site/assets/img/examples/.

    python3 scripts/capture_example_screenshots.py            # every shot
    python3 scripts/capture_example_screenshots.py counter    # both layouts for one app

Chart reference screenshots are produced separately by chart-gallery's
`generate_real_chart_doc_screenshots` live test.
"""

from __future__ import annotations

import json
import os
import socket
import subprocess
import sys
import time
import tempfile
import urllib.request
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT_DIR = ROOT / "website" / "site" / "assets" / "img" / "examples"
TARGET_DIR = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
ARTIFACTS = TARGET_DIR / "example-captures"


@dataclass
class Shot:
    name: str
    package: str
    binary: str
    width: int = 1280
    height: int = 800

    @property
    def settle_ms(self) -> int:
        return 2500 if self.package == "product-browser" else 350


# Public applications only. Render the real app at both widths, not a crop or a design mock.
SHOTS = [
    Shot(folder.name + suffix, binary, binary, width, height)
    for folder in sorted((ROOT / "examples").iterdir())
    if (folder / "Cargo.toml").is_file()
    for binary in ["interactive-canvas-example" if folder.name == "interactive-canvas" else folder.name]
    for suffix, width, height in [("", 1280, 800), ("-compact", 390, 844)]
]


def free_port() -> int:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def command(port: int, payload: dict, timeout: float = 60.0) -> dict:
    request = urllib.request.Request(
        f"http://127.0.0.1:{port}/cmd",
        data=json.dumps(payload).encode(),
        headers={"content-type": "application/json"},
    )
    with urllib.request.urlopen(request, timeout=timeout) as response:
        return json.loads(response.read())


def wait_ready(port: int, process: subprocess.Popen, timeout_s: float = 60.0) -> None:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise RuntimeError(f"app exited early with status {process.returncode}")
        try:
            if "nodes" in command(port, {"cmd": "GetTree"}, timeout=3.0):
                return
        except OSError:
            pass
        time.sleep(0.5)
    raise RuntimeError("app did not answer live test control in time")


def build(packages: list[str]) -> None:
    # Debug builds render identically and avoid the release profile's slow whole-program optimisation.
    args = ["cargo", "build", "--locked", "--bins"]
    for package in packages:
        args += ["-p", package]
    print("building:", " ".join(packages), flush=True)
    subprocess.run(args, cwd=ROOT, check=True)


def capture(shot: Shot) -> Path:
    binary = TARGET_DIR / "debug" / shot.binary
    port = free_port()
    env = dict(os.environ, FISSION_TEST_CONTROL_PORT=str(port), FISSION_BACKGROUND_TEST="1")
    with tempfile.TemporaryDirectory(dir=ARTIFACTS) as workspace:
        # Never capture a user's real data. Write projects only through the app UI.
        env["FISSION_STORE_PATH"] = str(Path(workspace) / "projects.sqlite")
        with (ARTIFACTS / f"{shot.name}.log").open("w") as log:
            process = subprocess.Popen([str(binary)], cwd=ROOT, env=env, stdout=log, stderr=log)
            return capture_window(shot, port, process)


def capture_window(shot: Shot, port: int, process: subprocess.Popen) -> Path:
    def execute(payload: dict) -> None:
        response = command(port, payload)
        if response.get("status") != "Ok":
            raise RuntimeError(f"{shot.name}: {payload['cmd']} failed: {response}")

    ready = False
    try:
        wait_ready(port, process)
        ready = True
        execute({"cmd": "SimulateResize", "width": shot.width, "height": shot.height})
        time.sleep(shot.settle_ms / 1000)
        if shot.package == "store-sqlite":
            for number, name in enumerate(("Northbank Library", "Logo exploration", "Mobile checkout"), 1):
                execute({"cmd": "TapText", "text": "Project name"})
                execute({"cmd": "TypeText", "text": name})
                execute({"cmd": "TapText", "text": "Create"})
                deadline = time.monotonic() + 8
                while time.monotonic() < deadline:
                    items = command(port, {"cmd": "GetText"}).get("items", [])
                    labels = {item.get("text") for item in items}
                    # The input may still contain the draft. Wait for the saved row.
                    if {name, f"#{number:03d}", "Project name"} <= labels:
                        break
                    time.sleep(0.1)
                else:
                    raise RuntimeError(f"Project did not appear: {name}")
        if shot.package == "product-browser":
            items = command(port, {"cmd": "GetText"}).get("items", [])
            if not any((item.get("text") or "").startswith("$") for item in items):
                raise RuntimeError("The live catalogue is not ready; keeping the previous screenshot")
        path = OUT_DIR / f"{shot.name}.png"
        execute({"cmd": "Pump"})
        execute({"cmd": "Screenshot", "path": str(path)})
        return path
    finally:
        try:
            if ready and process.poll() is None:
                command(port, {"cmd": "Quit"}, timeout=5.0)
        except (OSError, ValueError):
            pass
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)


def main() -> int:
    prefixes = sys.argv[1:]
    shots = [s for s in SHOTS if not prefixes or any(s.name.startswith(p) for p in prefixes)]
    if not shots:
        print("no shots match", prefixes)
        return 1
    ARTIFACTS.mkdir(parents=True, exist_ok=True)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    build(sorted({s.package for s in shots}))
    failures = 0
    for shot in shots:
        try:
            path = capture(shot)
            print(f"captured {shot.name}: {path.relative_to(ROOT)}", flush=True)
        except Exception as error:  # noqa: BLE001 - report every shot, then exit non-zero
            failures += 1
            print(f"FAILED {shot.name}: {error}", flush=True)
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
