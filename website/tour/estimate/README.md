# Estimate a website and mobile app

This is the finished Rust project for the Fission homepage tutorial. The
example prices come from JAM Data Solutions (https://jam-data-solutions.com/).
A website and app cost £600 together, plus £45 a page and £80 a screen.

## Run the desktop app

Install Rust and Cargo: https://rust-lang.org/tools/install/
Open a fresh terminal. Check rustc --version and cargo --version.

- Windows: Visual Studio C++ Build Tools and the Windows SDK.
- macOS: Command Line Tools for Xcode (xcode-select --install).
- Linux: a desktop session, C compiler, pkg-config, Wayland, xkbcommon
  and Vulkan development packages. On Debian or Ubuntu you can use:

      sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev libvulkan-dev

Open a terminal in the directory that contains this README and Cargo.toml:

    cargo run

The first build downloads and compiles the dependencies. You should see
four pages, three screens and £1,020. Click Add screen. The fourth screen
costs £80, bringing the quote to £1,100. Click Reset, then Add page. That
should give you £1,065 instead. Close the window before running the tests.

## How it works

The desktop launch starts in src/main.rs, which calls run_desktop in src/lib.rs.
The latter opens Calculator with a new Quote. Both are in src/app.rs. Quote
stores the page and screen counts. The total method works out the cost each
time Calculator needs to show it. Follow the button with the key add-screen
to see which count changes when you press it.

src/labels.rs provides English and Spanish labels and formats the total.
Change en-GB to es-ES in run_desktop and run the app again to see Spanish.

## Test a real button

    cargo test --test quote
    cargo test --test controls

The first test checks that Add screen increases the screen count and the price
without changing the page count. The other three tests cover pages, Reset and
Spanish labels on a narrow display. All four run without a desktop window.

To see the same interaction in a real window, run this in a desktop session:

    cargo test --test window -- --ignored

It saves estimate-before.png and estimate-after.png in this directory.

## Prepare additional targets

Set your own app ID in fission.toml before preparing a build for distribution.
Install the CLI and initialise any missing platform files in this directory.

    cargo install cargo-fission --version 0.16.0 --locked
    fission init .

### Android

Install a JDK, the SDK and NDK, then connect a phone or start an Arm64
emulator. See https://fission.rs/blog/set-up-rust-android-gui-development-with-fission/
Use this estimate folder throughout. Resolve missing tools reported by doctor
before you run the app.

    fission add-target android
    rustup target add aarch64-linux-android
    fission doctor android
    fission devices
    fission run --target android

### iOS

Use an Apple silicon Mac with Xcode and an iPhone simulator.
See https://fission.rs/blog/set-up-rust-ios-development-with-fission/

    fission add-target ios
    rustup target add aarch64-apple-ios aarch64-apple-ios-sim
    fission doctor ios
    fission devices
    fission run --target ios

### Web

Install wasm-pack if necessary (cargo install wasm-pack). Open the local
address printed by fission run. See platforms/web/README.md once generated.

    rustup target add wasm32-unknown-unknown
    fission add-target web
    fission run --target web
