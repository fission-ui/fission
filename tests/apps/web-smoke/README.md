# Web Smoke

This is the browser target for tests of touch, key and IME delivery, accessible DOM controls and glyph fallback. Compiling it for the host is useful for wiring, but does not exercise browser input.

From the repository root: `cargo test --locked -p web-smoke`. See [the regression suite](../../README.md) for checks that need a separate host.

## Targets

The project is configured for:

- Android
- iOS
- Linux
- macOS
- Web
- Windows

## Run it

Desktop:

```bash
fission run --project-dir tests/apps/web-smoke
```

Web:

```bash
fission run --target web --project-dir tests/apps/web-smoke
```

iOS simulator:

```bash
fission run --target ios --project-dir tests/apps/web-smoke
```

Android emulator:

```bash
fission run --target android --project-dir tests/apps/web-smoke
```

## What to look at

- [`fission.toml`](fission.toml) lists the enabled targets and app id.
- [`src/app.rs`](src/app.rs) contains the shared state, reusable input reducers, and Compose widget tree.
- [`src/lib.rs`](src/lib.rs) provides the desktop, mobile, Android, and web entrypoints.
- [`src/main.rs`](src/main.rs) delegates to the correct entrypoint for each target.
- [`platforms/web/`](platforms/web) contains the generated web host page and helper scripts.
- [`platforms/ios/`](platforms/ios) and [`platforms/android/`](platforms/android) contain generated mobile packaging, run, and smoke-test scripts.

## Features exercised

- Fission CLI project configuration through `fission.toml`.
- Desktop, web, Android, and iOS shell startup from the same app code.
- WASM entrypoint through `wasm-bindgen`.
- Android `android_main` integration.
- Generated platform scripts for local runs and smoke tests.

## Learning path

Start with [`src/app.rs`](src/app.rs). It deliberately goes beyond a counter to qualify text input, password and verification fields, scrolling, focus, browser defaults, and larger repeated content. Then compare [`src/lib.rs`](src/lib.rs) and [`src/main.rs`](src/main.rs) to see how that same Compose app is mounted into each target shell.
