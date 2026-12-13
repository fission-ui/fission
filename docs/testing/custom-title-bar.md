# Custom title bar qualification

The example is `examples/custom-title-bar`. Build it with:

```sh
cargo build -p custom-title-bar --locked
cargo test -p custom-title-bar --locked
xvfb-run -a cargo test --locked -p custom-title-bar --test live_e2e -- --ignored --test-threads=1
cargo test -p fission-core --lib --test window_drag_region --test button_focus_click --locked
cargo test -p fission-shell-winit --lib --locked
cargo check -p fission-shell-winit --features tray --locked
cargo check -p fission-shell-winit --target wasm32-unknown-unknown --locked
```

The focused tests cover authoring/lowering and retained hit testing, interactive
and disabled descendants, double-click boundaries, edge resize directions,
shutdown cancellation, default decorations, button capture across focus-ring
changes, and native control keys carrying
text. The focus-ring regression fails on the previous implementation: the press
rebuild renumbers the text hit target, so release cancels the click. The ring now
uses an explicit derived identity and a pointer-transparent wrapper so a press
on button padding also retains the underlying target. Tab/Enter/Escape must keep their key identity even when a native backend
attaches control text; literal Space must activate an ordinary button while
remapped, printable keyboard-layout output remains authoritative.

## Native GNOME/Wayland probe

Use an isolated Ubuntu desktop VM with GNOME/Wayland, Python 3 and `python3-gi`.
Run the app and probe in the same user/session. The shell must expose Mutter's
RemoteDesktop D-Bus interface. The probe creates and stops its own virtual input
session, starts and reaps its own app, and uses real compositor input for pointer
presses, typing, focus navigation and button activation. LiveTest supplies semantic
queries and screenshots; it does not inject mouse presses or window operations.

For compositor state observation, open GNOME's own developer console in this
isolated session (Alt+F2, `lg`), evaluate `global.context.unsafe_mode = true`, then
close the console/overview. This enables Shell Eval only in the disposable test
session. The probe reads the actual app window by its PID and activates it; after
minimization it asks the compositor to restore that same window. It does not
replace the compositor or infer native success from a reducer/UI label.

```sh
python3 crates/shell/fission-shell-winit/tests/custom_title_bar_wayland.py \
  --binary "$PWD/target/debug/custom-title-bar" \
  --output target/custom-title-bar-results
```

Headless sessions can pass `--session-bus-address-file PATH` containing the
session's D-Bus address. Set `XDG_RUNTIME_DIR` and `WAYLAND_DISPLAY` for the same
compositor. The probe creates its virtual input seat before launching the app,
then sends pointer motion from outside the window so the native backend receives
an enter/motion event before any click. It clears background-test mode and X11's
`DISPLAY`, uses an available loopback LiveTest port, disables caret blinking, and
requests the existing software renderer.

For Spanish qualification, configure the example's `Env.locale` as `es-ES`
before building, then pass `--locale es-ES` to the same probe. The option selects
expected translated text; the app supplies its normal translation bundles.

A passing `results.json` records the executable SHA-256, OS, actual native bounds
and the completed assertions. Exceptions record the failure and available tree/
screenshot evidence, terminate the app, and stop the owned input session.

Assertions:

1. Native decorations are hidden.
2. Native Ctrl+A and typing replace the starter note without moving the window.
3. The footer counts two words, excluding the note heading.
4. Shift+Tab reaches Maximize; Enter maximizes. The compositor state and app's
   observed state/Restore label agree; a native click on Restore button padding leaves maximization.
5. Native Space toggles Maximize/Restore and a literal space appears in the note.
6. A native title-area press/motion moves the window without resizing it.
7. Native double-clicks maximize and restore.
8. A native corner drag resizes the undecorated window.
9. A native resize to 400px keeps the note value and all window buttons inside
   the window bounds. Wait for the resized layout before querying/capturing it;
   the semantic visibility flag alone does not reject offscreen overflow. The
   VM capture also allows two seconds for native resize presentation to settle
   and pumps a completed native frame before the screenshot.
10. Minimize sets the compositor's minimized state; compositor restoration makes
   the window usable again.
11. Close offers a choice. Keep editing restores the same note. Close again,
    choose Discard changes and verify a successful exit within ten seconds.

## Coverage boundary

The native interaction probe targets GNOME/Wayland. macOS unit/compile checks do
not qualify AppKit window interaction, and Web/WASM compilation does not qualify
Windows behavior. The bundled winit macOS backend supports native moving but
returns NotSupported for drag-resize; Fission falls through to ordinary input and
does not supply a macOS resize fallback. Window managers may apply their own
maximize/minimize policies. Physical GPU/CPU measurements for #256 are separate
from this feature's compositor-state assertions.

## Historical VM run (before Scratchpad)

These results apply to the previous title-bar fixture, not the current editor.

Ubuntu 25.10, GNOME/Mutter 49, native Wayland, an ARM64 Linux VM and
Mesa/llvmpipe. All eleven assertions passed with real OS input. The initial native
window was 800×600 at (112, 100); keyboard maximization produced 1024×736
at (0, 32). The title drag moved the restored window to (142, 110) without
changing its size. Corner resize produced 840×620, then the example wrapped its controls at 400×470 while retaining the note.
Minimize was observed as
`true` before compositor restoration. Native Close exited with status 0.

English and Spanish pass the same eleven native assertions. The controls retain
their intrinsic width and can wrap when translated labels need more room.
Initial, typed, maximized, resized and 400px captures were inspected. The probe also
exposed and rejected native Tab/Enter text routing and the focus-ring capture
bug before their corrections. The checked-in tests preserve both regressions.
