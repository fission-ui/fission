# fission-shell-winit

Shared winit + Vello runtime for Fission applications.

This crate holds the common event loop, rendering pipeline, input routing, and test-control
transport used by both `fission-shell-desktop` and `fission-shell-mobile`.

## Architecture

```
WinitApp<S, W>
  |
  +-- Runtime         (fission-core: state management, action dispatch, animation ticking)
  +-- LayoutEngine    (fission-layout: flexbox layout computation)
  +-- Pipeline        (IR diffing, layout, paint, display list generation)
  +-- VelloRenderer   (fission-render-vello: GPU rasterization via Vello + wgpu)
  +-- VelloTextMeasurer (font context, text shaping via Parley + Fontique)
  +-- DesktopClipboard (or in-memory clipboard fallback on mobile)
  +-- DesktopImeHandler (IME composition via winit)
  +-- VideoBackend    (macOS AVFoundation video, or mock on other platforms)
  +-- TestControl     (optional HTTP server for automated UI testing)
```

The main entry point is `WinitApp::new(root_widget)`, which creates a winit event loop and runs
the full build-layout-paint-present cycle on every frame.

## `WinitApp`

The generic `WinitApp<S, W>` owns the shared application lifecycle.

### Construction

```rust
use fission_shell_winit::WinitApp;

WinitApp::new(MyRootWidget)
    .with_title("My App")
    .with_state_init(|state| {
        state.counter = 42;
    })
    .with_startup_action(AppStarted)
    .with_async(|asyncs| {
        asyncs.register_job(FETCH_JOB, fetch_job_handler);
    })
    .with_key_handler(|state, key, mods| {
        // Return true if handled, false to pass to framework
        false
    })
    .with_sync_env(|state, env| {
        env.theme = if state.dark_mode { Theme::dark() } else { Theme::default() };
    })
    .with_frame_hook(|state| {
        // Runs on every AboutToWait event.
        // Keep this for synchronous polling or platform wakeups only.
        // Return true to request a redraw.
        false
    })
    .with_async(|asyncs| {
        asyncs.register_operation_capability(MY_CAPABILITY, |request, _ctx| async move {
            Ok(MyCapabilityOk::default())
        });
    })
    .run()
    .unwrap();
```

### Builder methods

| Method | Purpose |
|--------|---------|
| `with_title(title)` | Set the window title. |
| `with_state_init(f)` | Mutate the initial `S` state before the first frame. Keep this synchronous and cheap. |
| `with_startup_action(action)` | Dispatch one action after the runtime is ready. Use this to kick off startup jobs or services without blocking first paint. |
| `with_async(f)` | Register typed async jobs, services, and capability handlers on the shell-owned async host. |
| `with_key_handler(f)` | Register an app-level key handler that intercepts before the framework. The handler receives `(&mut S, &KeyCode, modifiers)` and returns `true` if consumed. |
| `with_sync_env(f)` | Synchronize `Env` from app state each frame (e.g., theme switching). |
| `with_frame_hook(f)` | Register a callback that runs on every `AboutToWait` event. Return `true` to request a redraw. Prefer startup actions, async jobs, services, or timer resources for app lifecycle work. |
| `with_env(env)` | Replace the default `Env`. |
| `register_reducer(id, f)` | Register a single action reducer. |
| `absorb_registry(registry)` | Absorb an entire `ActionRegistry<S>` for bulk reducer registration. |

### Frame cycle

Each `RedrawRequested` event triggers:

1. **Effect drain** -- pending effects from the previous frame are dispatched.
2. **Build** -- the root component converts into a `Widget` tree; portals are collected.
3. **InternalLower** -- the `Widget` tree is lowered to `CoreIR` (intermediate representation).
4. **Pipeline update** -- IR diff, layout computation, display list generation.
5. **Render** -- Vello rasterizes the display list to a GPU texture.
6. **Present** -- the texture is blitted to the window surface.

## `Pipeline`

The render pipeline (`Pipeline`) manages incremental updates:

- **IR diffing** via `fission-core::diff::diff_ir` identifies structurally changed nodes.
- **Incremental layout** only recomputes dirty subtrees (unless the viewport resized).
- **Paint caching** stores display list segments per node, keyed by content hash.
- **Video surface collection** extracts video embed rects for platform compositing.

### Key fields

| Field | Purpose |
|-------|---------|
| `prev_ir` | The CoreIR from the previous frame (used for diffing). |
| `last_snapshot` | The most recent `LayoutSnapshot` with computed rects for every node. |
| `paint_cache` | Per-node display list cache: `HashMap<WidgetId, (hash, Vec<DisplayOp>)>`. |
| `video_surfaces` | Video rects to hand off to the platform video backend. |

## Environment variables

| Variable | Default | Purpose |
|----------|---------|---------|
| `FISSION_MAX_FPS` | `60` | Maximum frame rate (throttled via `WaitUntil`). |
| `FISSION_RENDERER` | `auto` | Select the renderer. Native targets accept `auto`, `native-vello-gpu`, `native-vello-cpu`, or `native-software`. Web accepts `auto`, `webgpu-vello`, or `canvas2d-software` via `globalThis.FISSION_RENDERER` or the `?fission_renderer=` query parameter. |
| `FISSION_VELLO_USE_CPU` | `false` | Native compatibility escape hatch that asks Vello to use its CPU mode while still presenting through the GPU surface. |
| `FISSION_TEXTINPUT_BLINK` | Renderer-dependent | Enable/disable cursor blinking in text inputs. Blinking defaults on for GPU renderers and off for CPU software renderers; set to `1` to opt into blinking on a software renderer. |
| `FISSION_TEXTINPUT_BLINK_MS` | `530` | Cursor blink period in milliseconds. |
| `FISSION_USE_SYSTEM_FONTS` | `false` | Include system fonts in the font collection. |
| `FISSION_TEXT_TRACE` | `false` | Trace text input latency, focus IDs and event routing to stderr without logging typed characters. |
| `FISSION_SCROLL_TRACE` | `false` | Enable scroll event tracing to stderr. |
| `FISSION_TEST_CONTROL_PORT` | (none) | Start an HTTP test control server on this port. |
| `FISSION_WEB_TEST_CONTROL` | (none) | Web only: include the test bridge when present at WASM compile time. Use `1`; setting it after compilation has no effect. |

The [complete environment-variable reference](https://fission.rs/reference/config/environment-variables/) covers the additional renderer, diagnostics, storage, build, packaging, signing, and publishing variables and distinguishes compile-time switches from runtime settings.

## Test control

When `FISSION_TEST_CONTROL_PORT` is set, the shell spawns a TCP server that accepts JSON commands from `fission-test-driver::LiveTestClient`. This enables automated UI testing by sending tap, scroll, type, screenshot, and semantic tree queries over HTTP. See the `fission-test-driver` crate for the client API.

`fission test --target web` builds the browser bridge with a dedicated compiler
configuration. Direct WASM builds can set `FISSION_WEB_TEST_CONTROL=1`; the
shell build script makes the switch part of Cargo's artifact fingerprint so
test and production outputs cannot collide in the cache.

## Platform support

### Native documents and printing

Request file picking and PDF printing through reducer effects. Android document
URIs and iOS security-scoped document URLs remain host-owned: use the returned
`SaveFileDestination` rather than treating a display name as a filesystem path.
An expired one-shot input stream fails before Android opens or truncates a saved
document. A provider or I/O failure during a write is still an error, not an
atomic-save guarantee.

iOS save destinations use the document picker's move operation, which returns
an accessible security-scoped URL. Import reads use the coordinator's supplied
URL and take a private snapshot while access is coordinated; consuming that
snapshot does not keep an external document open.

On sandboxed macOS, `PICK_OPEN_FILES` retains each `NSOpenPanel` URL and returns
a bounded, single-consumer stream. The host activates the URL's security scope
before opening the file and keeps it active until the stream is exhausted or
dropped. Consumers should import selected database files into their own managed
storage; the stream does not make the picked file a live SQLite connection.

After a macOS save, `READ_PICKED_FILE` can stream the selected destination back
through its opaque handle. macOS reactivates the retained `NSSavePanel` URL's
security scope while the stream is consumed and never returns the URL or path to
the app. This supports reopening the file's contents for import or validation;
other hosts currently report this operation as unsupported.

This read stream does not make a provider-backed save destination a live
PersonalDB database. Zoffice's current Save As fork job and
`ZofficeOfficeStore::open` require a `PathBuf`, while a stream provides only
sequential bytes. To retarget the live database without copying it, the
end-to-end contract must replace `ForkNativeSaveAsRequest.destination_path`
with an opaque provider identity. The PersonalDB adapter must open a
host-owned database-file provider and keep its lease for the full connection
lifetime, implementing SQLite's random reads and writes, truncate, sync, and
locking through that provider. On macOS, Fission can keep the selected URL and
security-scope lease inside the provider; serialized app state and job payloads
must carry only the opaque identity. The current Fission capability API does
not yet transfer such a long-lived provider into PersonalDB, so opaque Save As
cannot currently retarget the live database or save later in place. Copying the
snapshot into a local database and streaming snapshots back can support
import/export, but duplicates storage and does not provide direct live-file
semantics.

Android printing stages the PDF in the application's private cache, copies it
to the system spooler on a bounded background writer, and honours cancellation
during the copy. The original PDF is not rasterised. The adapter reports that
it wrote all pages; Android's spooler applies the user's selected print range.
The staged file is removed when the print adapter finishes. Application-supplied
page/copy overrides remain unsupported on Android; choose them in the system
print sheet. A successful `Presented` result means that sheet opened, not that
paper has been printed.

Use the matching Fission CLI when upgrading Android apps. Normal Android
packaging refreshes known, unmodified generated Java capability bridges. It
preserves custom Java: if that bridge is obsolete, packaging stops and writes a
`.java.fission-new` candidate alongside it. Merge that implementation, including
its API signatures, before rebuilding; changing only the version marker is not
an upgrade.

- **Desktop**: used by `fission-shell-desktop`
- **iOS / Android**: used by `fission-shell-mobile`
- **Web**: used by `fission-shell-web`; WebGPU/Vello is the default renderer when the browser exposes a usable WebGPU adapter, and Canvas2D/software remains the compatibility fallback.
