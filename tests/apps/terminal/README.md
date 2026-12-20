# Terminal

Exercise the session, viewport and selection together. A failed PTY launch must show an error without polling a missing session. The desktop LiveTests send real input, switch surfaces and check visible output, clipboard and scrollback.

From the repository root: `cargo test --locked -p terminal`. See [the regression suite](../../README.md) for checks that need a separate host.

## Run it

```bash
cargo run -p terminal
```

## Check typing on macOS

Run `FISSION_TEXT_TRACE=1 cargo run --locked -p terminal` from the repository root.
Click inside the terminal, then use the physical keyboard to type `echo fis734`.
Stop before Return. The whole command should already be visible. Press Return
and check for a separate line containing just `fis734`. Repeat in the embedded
terminal with the same keyboard layout, input source and shell.

The launching terminal shows the event category, focus IDs before and after
dispatch, and the route. The trace omits typed characters. For this fixture,
`route=custom` means the terminal consumed the event. In an app with several
custom views, compare `focus_after` on `pointer_down` with `focus_before` on
the next `keyboard:character`. `route=app` means the app intercepted the
key. An IME may send `ime_preedit` events instead of character keys; only the
committed text should reach the shell. If dispatch succeeds but nothing appears,
check PTY echo and repaint separately.

The desktop LiveTest checks the echo before Enter with individual key events.
It bypasses AppKit, so it cannot replace the physical-key check.

If the text appears but the caret is horizontally displaced, check whether a
font from the theme's monospace stack is available. The grid uses fixed-width
cells. Compare with `FISSION_USE_SYSTEM_FONTS=1` on a host with a monospace
font installed; a proportional fallback can make the caret drift along a row.

## What to look at

- [`src/main.rs`](src/main.rs) starts the app defined in [`src/lib.rs`](src/lib.rs).
- `TerminalExampleState` stores the current working directory, active terminal session, and redraw epoch.
- `StartTerminal` and `PollTerminal` show manual action registration for reducers that need access to `ReducerContext`.
- `ctx.resources.timer(...)` shows how a `TimerResource` drives polling.
- `TerminalView` and `TerminalSession` are the host-backed terminal pieces enabled by the `terminal-widget` feature in [`Cargo.toml`](Cargo.toml).

## Features exercised

- `TerminalSession::spawn(...)` for launching a shell.
- `TerminalView` rendering inside normal Fission layout.
- Timer resources for periodic polling.
- Manual `Action` implementations for explicit action identity.
- Desktop shell integration for a host-backed widget.

## Learning path

Read `start_terminal` first, then `poll_terminal`, then the timer registration in `TerminalExampleApp::build`. That flow shows how the app starts a host resource, checks for changes, and asks Fission to rebuild only when the terminal has new output.
