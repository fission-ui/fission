#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname "${BASH_SOURCE[0]}")" && pwd)
PROJECT_DIR=$(cd -- "$SCRIPT_DIR/../.." && pwd)
ICON_SOURCE="${FISSION_APP_ICON:-$PROJECT_DIR/assets/app-icon.png}"
if [[ ! -f "$ICON_SOURCE" || ! -r "$ICON_SOURCE" ]]; then
  printf 'Cannot read iOS app icon: %s\n' "$ICON_SOURCE" >&2
  exit 1
fi
TARGET="${IOS_SIM_TARGET:-aarch64-apple-ios-sim}"
PROFILE="${IOS_SIM_PROFILE:-debug}"
PACKAGE_NAME="mobile-smoke"
BUNDLE_ID="${IOS_BUNDLE_ID:-ai.worka.fission.mobile-smoke}"
DISPLAY_NAME="${IOS_DISPLAY_NAME:-MobileSmoke}"
EXECUTABLE_NAME="${IOS_EXECUTABLE_NAME:-MobileSmoke}"
BUNDLE_NAME="${IOS_BUNDLE_NAME:-$DISPLAY_NAME.app}"
IOS_MARKETING_VERSION="${IOS_MARKETING_VERSION:-0.1.0}"
IOS_BUILD_NUMBER="${IOS_BUILD_NUMBER:-1}"
BUILD_DIR="$SCRIPT_DIR/build/$PROFILE"
BUNDLE_DIR="$BUILD_DIR/$BUNDLE_NAME"

BUILD_ARGS=(build --manifest-path "$PROJECT_DIR/Cargo.toml" --target "$TARGET" --package "$PACKAGE_NAME")
ARTIFACT_DIR=debug
if [[ "$PROFILE" == "release" ]]; then
  BUILD_ARGS+=(--release)
  ARTIFACT_DIR=release
fi

cargo "${BUILD_ARGS[@]}"
TARGET_DIR=$(python3 - <<'PY' "$PROJECT_DIR/Cargo.toml"
import json
import subprocess
import sys

manifest = sys.argv[1]
metadata = json.loads(
    subprocess.check_output(
        ["cargo", "metadata", "--manifest-path", manifest, "--format-version", "1", "--no-deps"]
    )
)
print(metadata["target_directory"])
PY
)

rm -rf "$BUNDLE_DIR"
mkdir -p "$BUNDLE_DIR"
cp "$TARGET_DIR/$TARGET/$ARTIFACT_DIR/$PACKAGE_NAME" "$BUNDLE_DIR/$EXECUTABLE_NAME"
chmod +x "$BUNDLE_DIR/$EXECUTABLE_NAME"
cp "$SCRIPT_DIR/Info.plist" "$BUNDLE_DIR/Info.plist"
PLUTIL=$(xcrun --find plutil 2>/dev/null || command -v plutil || true)
if [[ -z "$PLUTIL" ]]; then
  printf 'plutil not found. Install Xcode command line tools to package the iOS simulator app.\n' >&2
  exit 1
fi
"$PLUTIL" -replace CFBundleIdentifier -string "$BUNDLE_ID" "$BUNDLE_DIR/Info.plist"
"$PLUTIL" -replace CFBundleDisplayName -string "$DISPLAY_NAME" "$BUNDLE_DIR/Info.plist"
"$PLUTIL" -replace CFBundleName -string "$DISPLAY_NAME" "$BUNDLE_DIR/Info.plist"
"$PLUTIL" -replace CFBundleExecutable -string "$EXECUTABLE_NAME" "$BUNDLE_DIR/Info.plist"
cp "$ICON_SOURCE" "$BUNDLE_DIR/AppIcon.png"
printf 'APPL????' > "$BUNDLE_DIR/PkgInfo"
printf '%s\n' "$BUNDLE_DIR"
