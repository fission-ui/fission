# Editor

A small filesystem and multi-pane UI expose problems that single widgets can hide. The headless tests open [a fixture note](../../fixtures/editor), change sidebars and close named tabs. Each native test creates a private temporary project so Save, rename and delete never touch your working files.

From the repository root: `cargo test --locked -p fission-editor`. See [the regression suite](../../README.md) for checks that need a separate host.

## Run it

For a real desktop, run the LiveTests one at a time. On headless Linux prefix the command with `xvfb-run -a`.

```sh
cargo test --locked -p fission-editor --test live_e2e -- --ignored --test-threads=1
```

For manual exploration, run `cargo run -p fission-editor -- /path/to/disposable-project` with a directory you can safely change.

## What to look at

- [`src/main.rs`](src/main.rs) starts [the desktop shell](src/lib.rs), which takes the workspace directory as its first argument.
- [`src/model.rs`](src/model.rs) defines the shared editor state used by the feature panels.
- [`src/editor_surface.rs`](src/editor_surface.rs) lays out the editable `TextInput` and the [minimap](src/minimap.rs) beside it.
- [`src/file_tree.rs`](src/file_tree.rs), [`src/tab_bar.rs`](src/tab_bar.rs), [`src/status_bar.rs`](src/status_bar.rs), and [`src/menu_bar.rs`](src/menu_bar.rs) show persistent application chrome.
- [`src/command_palette.rs`](src/command_palette.rs), [`src/context_menu.rs`](src/context_menu.rs), [`src/completion_popup.rs`](src/completion_popup.rs), and [`src/hover_tooltip.rs`](src/hover_tooltip.rs) show overlay-style UI.
- [`src/lsp/`](src/lsp) and [`src/plugin/`](src/plugin) show how protocol and plugin concerns are separated from widget rendering.

## Features exercised

- Production-scale module organization for a desktop app.
- Text editing surfaces, diagnostics, search, menus, popups, and terminal embedding.
- `terminal-widget` feature use through [`Cargo.toml`](Cargo.toml).
- Test support through `fission-test` and `fission-test-driver` dev dependencies.

## Learning path

Begin with [`src/model.rs`](src/model.rs), then trace one feature at a time. For example, follow command palette state into [`src/command_palette.rs`](src/command_palette.rs), or follow diagnostics state into [`src/diagnostics_panel.rs`](src/diagnostics_panel.rs). The example is intentionally split so each feature can be studied without reading the whole app at once.
