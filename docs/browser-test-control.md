# Web test control and browser viewport tests

## Browser accessibility is independent of test control

A Web app renders pixels into a canvas. In a normal build the shell also
projects its visible semantics into the browser's accessibility tree. For
example, give a button a meaningful caption and a text input a label. A screen
reader can find both before anyone clicks the canvas. A semantics identifier
is useful for testing but isn't a substitute for the label. A plain `Text`
without semantics is paint, not a separate announcement. If a reader needs
that information, use the appropriate component (e.g. `ModalDescription`
for a dialog) or set `Text::semantics_label` to the localised copy.

The projected controls dispatch actions and focus changes to the same runtime
as the canvas. An editable field hands focus to the existing native input
for selection, the software keyboard and IME. It doesn't create a second
editor. A password's clear text must never appear in the projected control.
A link keeps its browser URL and supports opening in a new tab.

If you embed the app in a page that has its own controls, opt into
`BrowserDefaults::KEYBOARD` so Tab can move from the last projected control
to the rest of the page. A modal keeps traversal inside the dialog until
it closes. You don't need to install focus or pointer listeners on the canvas.

Check both trees. LiveTest's `GetTree` tells you what Fission retained;
Chromium's `Accessibility.getFullAXTree` tells you what the browser exposes.
The Web CI job compares them on desktop and mobile and exercises focus,
activation, modal traversal, scrolling and composition. With the test-enabled `tests/apps/web-smoke`
fixture served locally, run:

```sh
FISSION_WEB_SMOKE_URL='http://127.0.0.1:8126/?fission_renderer=canvas2d-software' \
  cargo test --locked -p fission-test-driver --lib browser::accessibility_tests \
    -- --ignored --nocapture --test-threads=1
```

## Enabling LiveTest

Compile the Web app with `FISSION_WEB_TEST_CONTROL=1` on the compiling command.
For a generated project, use:

```sh
FISSION_WEB_TEST_CONTROL=1 ./platforms/web/build-wasm.sh
fission serve-web --project-dir . --host 127.0.0.1 --port 8123
```

The existing `fission test --target web` path also enables test control when it
builds its Web fixture. A custom test host can serve the generated Web bundle.
There is no additional preview or review command requirement.

Use the existing Rust browser session authority, and retain the client while
changing viewport sizes:

```rust
use fission_test_driver::{BrowserTestOptions, LiveTestClient};
let client = LiveTestClient::launch_browser(
    BrowserTestOptions::new("http://127.0.0.1:8123/").fission_canvas(),
)?;
client.simulate_resize(390, 900)?;
let png = client.capture_screenshot_png()?;
```

The owned Chromium transport changes the host viewport in CSS pixels without
reloading the page, so runtime state, route and page identity survive. Device
scale and mobile mode retain their configured values (scale 1 and desktop mode
by default). Each CSS dimension must be 1–8192, with at most 16,777,216 CSS pixels
total. PNG dimensions include the configured scale. Invalid dimensions fail
before dispatch. Static DOM sessions use
`BrowserTestOptions::new(url)` and need no test bridge; their semantic/input
commands remain unsupported. Native `simulate_resize` retains its logical
viewport behaviour. Raw Web `SimulateResize` returns an `Error` containing
`unsupported_host` and the supported Rust driver call, without mutating runtime
dimensions: page JavaScript has no authority over Chromium's host viewport.

## Generic frame acknowledgement

An opt-in Web build exposes a read-only snapshot getter alongside the `submit`
and `poll` methods: `globalThis.__FISSION_TEST__.frame`. It returns the JSON
string `null` before successful renderer submission, then JSON text shaped as:

```json
{"width":390.0,"height":900.0,"frame":42,"phase":"submitted"}
```

The shared Rust protocol is `WebTestFrame` / `WebTestFramePhase`. Width and
height are the submitted frame's layout viewport in CSS pixels. The sequence
advances after successful submission within this page. `submitted` identifies
the shell's acknowledgement; it does not assert GPU readback or compositor
presentation. Parse the returned JSON string to get a snapshot; mutating that
value does not modify the shell's state.
Production builds expose neither the bridge nor this getter. No review-specific
global is involved.

The Chromium driver tracks full main-frame navigations. After a reload it waits
for the new Fission Web document to render a frame and expose its test bridge
before sending the next semantic command. If a navigation removes the bridge
during a read-only selector, text, or tree query, the driver waits for the new
document and repeats that query. It does not automatically repeat input or
other state-changing commands, so a reload cannot duplicate a user action.

LiveTest drivers use `submit(json)` and `poll(id)`. The bridge copies command
JSON into a fixed 4 MiB scratch area in the module's linear memory, then calls a
scalar Wasm export to parse and dispatch it. Larger commands receive a normal
`Error` response stating the size limit. `poll` calls scalar exports to
serialize a response into linear memory and returns that JSON as a string; it
returns the JSON text `null` while the response is pending. The diagnostics and
read-only frame getter also use JavaScript adapters over scalar exports (or the
diagnostics memory slot). This keeps the test bridge itself out of
wasm-bindgen's callback trampoline and string allocator. Completed response
entries are removed when collected, and at most 1,024 requests may be pending
or uncollected at once.

For a trapped poll in an opt-in test build, `pollDiagnostics()` returns a number
whose high bits are the last request ID and whose low two bits identify the last
completed poll stage: `1` entered response lookup, `2` received a response, and
`3` serialized its JSON string. A value stuck at stage `1` points to response
lookup; stage `2` points to serialization; stage `3` means the response JSON
bytes are ready in linear memory. The same value is stored at the byte offset
`pollDiagnosticsAddress` in the exposed `memory.buffer`, so a browser harness
can inspect it directly even if another Wasm callback traps. These memory
diagnostics are available only when the test bridge is enabled.

Web renderer diagnostics also publish the most recent stage timings as
`window.__FISSION_LAST_FRAME_STAGE_PERF`. On the Canvas2D software path,
`softwareRenderMs` measures the whole CPU render, including scene recording,
rasterization, and RGBA output copying. The new `softwareSceneRecordingMs`,
`softwareRasterizationMs`, and `softwareOutputCopyMs` fields split those costs.
`canvasUploadMs` measures canvas resizing, `ImageData` creation, and
`putImageData`. These fields distinguish scene work, pixel rasterization, and
transfer to the browser canvas; `renderPresentMs` remains the total for both
software rendering and canvas upload.

The driver verifies actual browser metrics, canvas CSS/backing dimensions and
the matching submitted-frame acknowledgement, crosses two browser animation
frames for paint, and checks again before capture. A changed viewport requires
a frame newer than the previous acknowledgement; a same-size request can verify
the existing matching frame. After a timeout, a same-size retry or screenshot
must still satisfy the outstanding newer-frame requirement. Capture validates
PNG dimensions, but content still needs visual review.

Operations use the browser options timeout capped at 60 seconds. Failure reports
last observed state; Chromium may already have changed size. Repair the cause
and retry through the same client. Drop and relaunch for a closed page or lost
host. Dropping a client releases only its owned Chromium process and CDP port.

For a failing live browser command, set
`FISSION_WEB_LIVE_HOLD_OPEN_AFTER_ERROR_MS` to keep the owned browser and CDP
connection open briefly after the command returns an error. The value is
clamped to 60 seconds, events continue to drain during the hold, and the
original command deadline and error are unchanged. The default is zero.

## Focused regression fixtures

`crates/tools/fission-test-driver/tests/fixtures/resize_app.rs` and
`resize_web.rs` provide a Rust/Fission counter, route and responsive layout.
Use them in a generated Web project with the existing build script; compile
`RESIZE_BASE_PATH=/repository-name/` for a mounted fixture and serve the bundle
at that path. No application UI is injected by the tests. Build a static DOM
site with the existing `fission site build` path and serve its output normally.

Run the ignored real-browser tests with `FISSION_RESIZE_WEB_URL` and
`FISSION_RESIZE_DOM_URL` set to those running fixtures:

```sh
cargo test -p fission-test-driver --test browser_resize -- --ignored --nocapture
```

They preserve counter/route/page identity across desktop → narrow → tablet →
desktop sizes, verify semantic bounds and captures, reject stale acknowledgements
and raw bridge resize, recover in the same session, and check owned resource
cleanup. Set `FISSION_RESIZE_OUTPUT` to retain PNG evidence. Run the internal
`production_canvas_has_no_test_control` test against a separately compiled
non-opt-in fixture using `FISSION_RESIZE_PRODUCTION_URL`.

The WebGPU resize regression uses the same opt-in fixture, served with
`?fission_renderer=webgpu-vello`, and requires a browser with a working WebGPU
adapter. It grows and shrinks the renderer in one Chromium session, exercising
the intermediate-texture config upload that previously recreated a mapped
buffer on every size change. The resize sequence includes 390px mobile and
800px tablet widths. Its screenshots read back the actual WebGPU intermediate
frame texture, rather than Chromium's headless swapchain capture, which can be
black. Readback failures and timeouts are reported explicitly; no replacement
CPU-rendered image is generated. The tests check dimensions and nonuniform
pixels, but those checks do not replace visual inspection. If
`FISSION_RESIZE_OUTPUT` is set, each capture is retained for that inspection:

```sh
FISSION_RESIZE_WEBGPU_URL=http://127.0.0.1:8123/?fission_renderer=webgpu-vello \
  cargo test -p fission-test-driver --test browser_resize \
  webgpu_renderer_resizes_without_recreating_mapped_config_buffer \
  -- --ignored --nocapture
```

The visual-review regression starts a fresh browser at 390 × 900. After the
first frame it runs `Pump` and `GetTree` and captures the composited page, just
like `fission test --target web --visual-review`. LiveTest trace messages do
not consume the review's error budget. Console errors, failed assertions,
exceptions and failed network requests still count.

On headless Linux hosts where Chromium's default WebGPU profile stalls after
the first frame, select the same SwiftShader Vulkan profile as the browser CI
job. This still exercises WebGPU. The profile also applies to the CLI.

```sh
FISSION_CHROME_WEBGPU_PROFILE=swiftshader-vulkan \
FISSION_RESIZE_WEBGPU_URL=http://127.0.0.1:8123/?fission_renderer=webgpu-vello \
  cargo test -p fission-test-driver --test browser_resize \
  webgpu_visual_review_pumps_and_captures_the_first_viewport \
  -- --ignored --exact --nocapture
```

The reload regression verifies that a WebGPU page commits a replacement
document, recreates the LiveTest bridge, initializes WebGPU again, and renders
after `window.location.reload()`:

```sh
FISSION_RESIZE_WEBGPU_URL=http://127.0.0.1:8123/?fission_renderer=webgpu-vello \
  cargo test -p fission-test-driver --test browser_resize \
  webgpu_renderer_reloads_and_recreates_live_test_bridge \
  -- --ignored --nocapture
```

The device-scale regression uses the same WebGPU URL and runs as
`webgpu_screenshots_preserve_device_scale_two_across_host_resize`. At scale 2,
an 800 × 900 CSS viewport must produce a 1600 × 1800 PNG; resizing it to
390 × 900 must produce 780 × 1800 without replacing the document. The driver
checks both the response dimensions and the decoded PNG. Only the explicit
Canvas2D unsupported-capture response permits a browser-host screenshot.
WebGPU map errors, queue failures and readback timeouts remain errors.
