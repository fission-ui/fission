# Mobile Smoke

Exercise the mobile shell using a small document. The host tests read the actual import stream, enforce size and encoding limits, and check cancellation. Running them locally does not prove that a device picker or print sheet works.

From the repository root: `cargo test --locked -p mobile-smoke`. See [the regression suite](../../README.md) for checks that need a separate host.

## Targets

The example supports:

- Desktop preview through `DesktopApp`.
- Android emulator/device through `MobileApp` and `android_main`.
- iOS simulator/device through `MobileApp`.

## Run it

Desktop preview:

```bash
cargo run -p mobile-smoke
```

iOS simulator:

```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
./tests/apps/mobile-smoke/platforms/ios/run-sim.sh
./tests/apps/mobile-smoke/platforms/ios/test-sim.sh
```

Android emulator:

```bash
rustup target add aarch64-linux-android
./tests/apps/mobile-smoke/platforms/android/run-emulator.sh
./tests/apps/mobile-smoke/platforms/android/test-emulator.sh
```

You can also use the CLI workflow:

```bash
fission run --target ios --project-dir tests/apps/mobile-smoke
fission run --target android --project-dir tests/apps/mobile-smoke
```

## What to look at

- [`src/lib.rs`](src/lib.rs) contains the shared app state, reducer, widget tree, mobile app construction, and Android entrypoint.
- [`src/main.rs`](src/main.rs) delegates to desktop or mobile entrypoints depending on the target.
- [`platforms/ios/run-sim.sh`](platforms/ios/run-sim.sh) and [`platforms/ios/test-sim.sh`](platforms/ios/test-sim.sh) show the simulator build, launch, and smoke-test flow.
- [`platforms/android/run-emulator.sh`](platforms/android/run-emulator.sh) and [`platforms/android/test-emulator.sh`](platforms/android/test-emulator.sh) show the emulator build, launch, and smoke-test flow.
- [`platforms/ios/Info.plist`](platforms/ios/Info.plist) and [`platforms/android/AndroidManifest.xml`](platforms/android/AndroidManifest.xml) show the mobile app metadata used by the generated bundles.

## Features exercised

- `MobileApp` startup for Android and iOS.
- `DesktopApp` preview for the same widget tree.
- Android `android_main` integration.
- iOS simulator packaging through generated platform scripts.
- Test-control port support for emulator/simulator smoke tests.

## Learning path

Read [`src/lib.rs`](src/lib.rs) first. Both shells dispatch `StartProbe` with
`with_startup_action`. Its [reducer](src/startup.rs) queues a background check
of the bundled PNG. Only the successful callback reveals the image probe and
logo. No animation, timer or input should be needed to get there.

## Exercise Android's keyboard connection

Use an unlocked emulator with a system keyboard, `adb` and Gradle on your PATH.
The first command builds and starts the smoke app. The second installs a test
APK and restarts **only the smoke app** under instrumentation. Substitute your
emulator serial from `adb devices`; the test will not accept a phone serial.

```bash
ANDROID_SYSTEM_IMAGE='system-images;android-35;google_apis;x86_64' \
  ./tests/apps/mobile-smoke/platforms/android/test-emulator.sh
bash tests/apps/mobile-smoke/platforms/android/test-text-input.sh emulator-5554
```

CI checks API 24 (before autofill), API 28 (autofill and a screen offset) and
API 35 (full view transform and the embedded accessibility delegate). On API
24–28 the host view remains available, but the embedded AccessKit delegate
needs APIs that aren't public until API 29. LiveTest taps the field
and reads the resulting widget state. The edits themselves go through the
GameActivity surface's Android `InputConnection`: composition, emoji, a UTF-16
selection, a second edit after refocusing and deletion. The counter must still
respond on each blur. This tests the Android bridge, not a particular vendor's
keyboard or an autofill provider.

## Check Android after an accessibility service disconnects

Run `platforms/android/test-emulator.sh` first. Leave the counter and **Tap**
button visible in the foreground. Use an emulator without a persistent
accessibility service, with the SDK's `platform-tools` on your path. Substitute
the serial shown by `adb devices`:

```bash
python3 tests/apps/mobile-smoke/platforms/android/test_accessibility.py --serial emulator-5554
```

UI Automator briefly enables accessibility to read the view hierarchy. Once it
exits, the next tap changes the counter while no service is listening. The app
must stay alive and a second inspection must expose the new count. The check
repeats the cycle, comparing the Android hierarchy, LiveTest text and process ID.
It uses the existing forwarded port (`FISSION_TEST_CONTROL_PORT`, default
`48761`) and does not change accessibility settings.

## Verify the iOS window is actually visible

The simulator health check can pass while UIKit displays only the background.
`test-sim.sh` reads the last layout through LiveTest's `GetTree` and requires
visible bounds for `mobile-smoke.startup.ready`. It never pumps a frame or
sends input. Keep the simulator screenshot check too: layout alone does not
prove that UIKit presented the pixels. Run the fixture on a Mac with a
scene-enabled SDK, using the same Fission CLI and
checkout as the app. Check that the lock contains the scene-aware
`fission-winit` (`0.30.13-fission.8` or later). A scene manifest alone does not
fix a host still using `fission.7`.

```bash
export IOS_SIM_DEVICE_ID="<simulator-udid>"
export CARGO_TARGET_DIR=/path/to/shared/build/mobile-smoke
cargo tree --locked -p mobile-smoke --target aarch64-apple-ios-sim -i fission-winit
./tests/apps/mobile-smoke/platforms/ios/test-sim.sh
xcrun simctl io "$IOS_SIM_DEVICE_ID" screenshot "$CARGO_TARGET_DIR/ios-launch.png"
```

Replace both placeholders before running these commands. Take the first
screenshot before tapping, resizing or rotating the simulator. In the simulator,
check that the logo, counter and button are visible. Tap the button once,
go to the Home Screen, then reopen the app without terminating it.
The counter should still show 1 and tapping again
should change it to 2. Capture the resumed screen with the same `simctl io`
command and a different filename. Repeat on the previous supported runtime.

For an automated focus check, run
`./tests/apps/mobile-smoke/platforms/ios/test-sim.sh --focus-input`. It first
requires the same unassisted startup, then taps the label field through
LiveTest, waits for focus and verifies the value after typing.

On a fresh debug launch with the software keyboard enabled, tap **Label**
(`mobile-smoke.label`). Type `Hello`, dismiss the keyboard, focus the field
again and append ` 2`. Check that the value is `Hello 2` and that the counter
still responds. Use the simulator keyboard for this check: setting text through
LiveTest alone does not exercise UIKit's keyboard configuration on focus.

## Native document and print qualification

[`src/document_probe.rs`](src/document_probe.rs) adds four explicit checks using
Fission's real host providers, not mock replacements. Text import consumes the
returned one-shot stream in a job and accepts at most 64 KiB of UTF-8. Visible
pending, cancelled, successful and failed states distinguish an opened system
surface from a completed operation. English and Spanish messages are checked-in
`i18n/*.properties` files: one literal `key=value` per line, split on the first
equals sign, with no escaping or interpolation syntax.

For the iOS simulator, use the normal project entrypoint with an existing device
and your approved target/cache directory on the shared drive. Use the Fission
CLI built from the same revision as this example.

```bash
export CARGO_TARGET_DIR=/path/to/shared/build/mobile-smoke
export CARGO_HOME="$CARGO_TARGET_DIR/cargo-home"
export FISSION_TEST_CONTROL_PORT=48711
fission run --target ios --project-dir tests/apps/mobile-smoke --device <simulator-udid>
```

Do not write fixtures directly into another application's sandbox. Save the
test document through its native picker, then use that actual file for import:

1. Choose **Save test note**, then cancel the native picker. Expect the cancelled
   status; any previous selected document and imported text remain unchanged.
2. Save again, choose a provider-backed destination and confirm. Expect a
   successful write of `fission-document-qa.txt`, not merely a selected filename.
3. Choose **Import a text document** and select that saved file. Expect its
   complete contents, including `Revision 1`, plus the byte count.
4. Choose **Write updated note** without picking a destination again. Import
   the same file again and verify `Revision 2`. This exercises the retained
   writable destination after its picker has closed.
5. Cancel the import picker. Expect the cancelled status and the previously
   imported text to remain. Repeat a successful import after cancellation to
   check that subsequent picker requests still work.
6. Choose **Print two-page PDF**. The checked-in 888-byte PDF has clearly
   numbered pages. Select only page 2 in the system sheet and verify the preview
   and actual output where printing is available. Cancel another print request
   and inspect the resulting status. Android's `Presented` outcome only confirms
   that the system print surface opened; it cannot prove printing finished.

The app's button semantic identifiers are `mobile-smoke.documents.save`,
`mobile-smoke.documents.import`, `mobile-smoke.documents.update` and
`mobile-smoke.documents.print`. Status and imported text use
`mobile-smoke.documents.status` and `mobile-smoke.documents.content`.
LiveTest can activate these Fission controls and inspect their results. The
native Files/print sheets are UIKit or Android UI, outside the Fission widget
tree: complete those steps manually or with platform UI automation. An app-only
LiveTest screenshot does not prove what the native sheet displayed. Capture the
whole simulator when recording native-sheet evidence:

```bash
xcrun simctl io <simulator-udid> screenshot /path/to/shared/qa/document-picker.png
```

The desktop preview can exercise import and printing with its native providers.
Path-based save/write requires an enabled filesystem provider; otherwise it
reports an explicit unsupported-capability error. Mobile save handles use the
native picked-file capability directly. No physical printing or provider-backed
device qualification is claimed by the fixture, source checks or unit tests.
