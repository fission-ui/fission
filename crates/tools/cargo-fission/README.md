# Fission CLI

Build, test and ship native cross-platform apps in Rust. The Fission CLI generates
platform projects, checks SDKs and runs your app on a device. When you're ready to
ship, use it to sign packages, check release content and publish to
[Google Play, App Store Connect or Microsoft Store](https://fission.rs/docs/release-and-distribute/app-stores/).

This Cargo package installs the first-party `fission` command:

- `fission init`
- `fission add-target`
- `fission doctor`
- `fission devices`
- `fission fmt`
- `fission run`
- `fission build`
- `fission test`
- `fission logs`
- `fission package`
- `fission readiness`
- `fission publish`

## Usage

Create a new app:

```sh
fission init my-app
```

Create a complete website without prompts:

```sh
fission init my-site --template website
fission add-target web --project-dir my-site
```

`--template website` selects the website source template. It creates a
`static-site` project with Rust home/about pages, reusable navigation/footer
widgets, design tokens, translations, target wiring, source assets, and
`WEBSITE.md` with the normal build, serve, test, package and publish paths.
Use the existing `add-target` command to select additional targets. Adding `web`
preserves the shared source and enables its existing WASM entrypoint; Web uses
hash routes so secondary routes survive direct visits and refresh on GitHub
Pages. No backend or website is provisioned or deployed.
`--template website` requires a new source directory; user instructions and other
pre-existing files are preserved. Existing apps should use `fission add-target`.

Immediately read generated `AGENTS.md` and linked guidance after init. If the
enclosing Git root has user instructions, read those and `AGENTS.fission.md`.
Keep generated `fission.toml` and edit Rust source, never generated HTML.

Register an existing app or example without overwriting existing files:

```sh
fission init existing-app
```

When the directory already has source, docs, assets, or platform files, `init` preserves them. It derives the package name from `Cargo.toml` when possible, detects existing `platforms/<target>/` folders, writes `fission.toml`, and creates only missing generated support files.

Create a new app against a local Fission checkout:

```sh
fission init my-app --local-path /path/to/fission
```

Add more platform targets:

```sh
fission add-target web ios android --project-dir my-app
```

Check local SDKs, emulators, browsers, and Rust targets:

```sh
fission doctor web ios android --project-dir my-app
```

List runnable devices and targets:

```sh
fission devices --project-dir my-app
fission devices --project-dir my-app --json
```

### Format Rust and Compose

Run `fission fmt` wherever you would run `cargo fmt`. Cargo selects packages,
your toolchain's rustfmt formats Rust (including Rust inside `fission_component!`),
and Fission formats the widget tree. Install rustfmt with
`rustup component add rustfmt` if needed. No nightly compiler or app build is required.

```sh
fission fmt
cargo fission fmt --all --check
fission fmt --manifest-path my-app/Cargo.toml -p my-app
fission fmt --file src/widgets/counter.rs
```

`--check` reports differences without writing files and returns a non-zero
status when anything needs formatting. `--file` only formats the named file,
without following its `mod` declarations. Use `#[rustfmt::skip]` on a component
to leave it as written.

For editors, `fission fmt --stdin --stdin-filepath src/lib.rs` reads an
unsaved buffer on stdin and returns formatted Rust on stdout. The path supplies
the edition and rustfmt settings. For rust-analyzer in VS Code:

```json
{
  "rust-analyzer.rustfmt.overrideCommand": ["fission", "fmt", "--stdin"]
}
```

Without a path, stdin mode uses the working directory. Pass `--edition 2024`
if the buffer needs a different edition.

### Run and attach to app output/logs

```sh
fission run --project-dir my-app
fission run --project-dir my-app --target web
fission run --project-dir my-app --target web --features fixtures
fission run --project-dir my-app --target android --device emulator-5554
fission run --project-dir my-app --target ios --device <simulator-udid>
```

`fission run` attaches by default. Use `--detach` to start the app and return, then use `fission logs` to attach later where the platform supports it:

```sh
fission run --project-dir my-app --target web --detach
fission logs --project-dir my-app --target web --follow
```

Build or run smoke tests without launching the full attached workflow:

```sh
fission build --project-dir my-app --target web --release
fission build --project-dir my-app --target web --features fixtures
fission test --project-dir my-app --target web
fission test --project-dir my-app --target ios --headless
```

## Current platform status

- `windows`, `macos`, `linux`: scaffolded and runnable through `fission run`
- `ios`: scaffolded by the CLI and runnable on the simulator through `fission run --target ios`
- `android`: scaffolded by the CLI and runnable on a device or emulator through `fission run --target android`
- `web`: scaffolded by the CLI and runnable in a browser through `fission run --target web`

The CLI writes platform state to `fission.toml` and creates `platforms/<target>/README.md` notes with the current prerequisites and next steps for each target. For iOS it also generates:

- `assets/app-icon.png` seeded from Fission's `docs/fission_logo.png`
- `platforms/ios/Info.plist`
- `platforms/ios/package-sim.sh`
- `platforms/ios/run-sim.sh`
- `platforms/ios/test-sim.sh`

For Android it also generates:

- `platforms/android/AndroidManifest.xml`
- `platforms/android/package-apk.sh`
- `platforms/android/package-aab.sh`
- `platforms/android/run-emulator.sh`
- `platforms/android/test-emulator.sh`

For Web it also generates:

- `platforms/web/index.html`
- `platforms/web/bootstrap.mjs`
- `platforms/web/build-wasm.sh`
- `platforms/web/run-browser.sh`
- `platforms/web/test-browser.sh`

The generated iOS bundle, Android package, and browser host page all use `assets/app-icon.png` as the default app icon seed.

## Android emulators and devices

On an x86_64 Linux host with the Android SDK, NDK and Gradle installed, add
the Rust target and an x86_64 system image, then run the emulator smoke test:

```sh
rustup target add x86_64-linux-android
sdkmanager "system-images;android-35;google_apis;x86_64"
fission add-target android --project-dir .
fission test --target android --headless --project-dir .
```

The emulator launcher uses the newest installed Google APIs image matching
the host architecture. On ARM64, install `aarch64-linux-android` and the
`arm64-v8a` image instead. Set `ANDROID_AVD_NAME` to reuse a named emulator.
An explicit `ANDROID_SYSTEM_IMAGE` selects its own API, tag and ABI.
If you also set `ANDROID_TARGET_TRIPLE`, the target must match that image.

Standalone APK and AAB builds still target ARM64, even on an Intel host.
To build an x86_64 APK without launching the emulator:

```sh
ANDROID_TARGET_TRIPLE=x86_64-linux-android fission build --target android --project-dir .
```

After upgrading the CLI, rerun `fission add-target android --project-dir .`
to refresh unmodified generated scripts and the Android launch theme. If you
customised the old scripts, compare any `.fission-new` files with your versions
before building. If you edited `platforms/android/res/values/styles.xml`, make
sure `FissionLaunchTheme` inherits from an AppCompat theme such as
`Theme.AppCompat.NoActionBar`. Otherwise the APK can build and install but
close before Android starts the Rust app.

### Java sources and Gradle dependencies

Declare native Android modules in `fission.toml`. For example:

```toml
[[native.modules]]
name = "playback"

[native.modules.android]
source_dirs = ["native/android/java"]
gradle_dependencies = ["androidx.media3:media3-exoplayer:1.6.1"]
```

Paths are relative to the project root. Both APK and AAB tasks apply the
generated `platforms/android/native-modules.gradle`. The CLI regenerates this
file from the manifest, so keep dependency and source-directory changes in
`fission.toml`. The generated project already uses Google Maven and Maven Central.

See also:

- `../../../docs/cli-and-targets.md`
- `../../../docs/platform-smoke-tests.md`
