#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname "${BASH_SOURCE[0]}")" && pwd)
ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [[ -z "$ANDROID_HOME" ]]; then
  case "$(uname -s)" in
    Darwin) ANDROID_HOME="$HOME/Library/Android/sdk" ;;
    *) ANDROID_HOME="$HOME/Android/Sdk" ;;
  esac
fi
export ANDROID_HOME
ADB="$ANDROID_HOME/platform-tools/adb"
EMULATOR_BIN="$ANDROID_HOME/emulator/emulator"
AVDMANAGER="${ANDROID_AVDMANAGER:-$ANDROID_HOME/cmdline-tools/latest/bin/avdmanager}"

# A specified image is authoritative even when no google_apis image exists.
SYSTEM_IMAGE="${ANDROID_SYSTEM_IMAGE:-}"
IMAGE_TAG=google_apis
IMAGE_ABI=""
API="${ANDROID_EMULATOR_API_LEVEL:-}"
if [[ -n "$SYSTEM_IMAGE" ]]; then
  image_pattern='^system-images;android-([a-zA-Z0-9._-]+);([a-zA-Z0-9._-]+);(arm64-v8a|x86_64)$'
  if [[ ! "$SYSTEM_IMAGE" =~ $image_pattern ]]; then
    printf 'Invalid ANDROID_SYSTEM_IMAGE: %s. Expected system-images;android-<api>;<tag>;<arm64-v8a|x86_64>.\n' "$SYSTEM_IMAGE" >&2
    exit 1
  fi
  IMAGE_API="${BASH_REMATCH[1]}"
  IMAGE_TAG="${BASH_REMATCH[2]}"
  IMAGE_ABI="${BASH_REMATCH[3]}"
  if [[ -n "$API" && "$API" != "$IMAGE_API" ]]; then
    printf 'ANDROID_EMULATOR_API_LEVEL=%s conflicts with ANDROID_SYSTEM_IMAGE=%s.\n' "$API" "$SYSTEM_IMAGE" >&2
    exit 1
  fi
  API="$IMAGE_API"
fi

TARGET="${ANDROID_TARGET_TRIPLE:-}"
if [[ -z "$TARGET" ]]; then
  case "${IMAGE_ABI:-$(uname -m)}" in
    x86_64|amd64) TARGET=x86_64-linux-android ;;
    *) TARGET=aarch64-linux-android ;;
  esac
fi
case "$TARGET" in
  aarch64-linux-android) FISSION_ANDROID_ABI=arm64-v8a ;;
  x86_64-linux-android) FISSION_ANDROID_ABI=x86_64 ;;
  *)
    printf 'Unsupported ANDROID_TARGET_TRIPLE: %s. Use aarch64-linux-android or x86_64-linux-android.\n' "$TARGET" >&2
    exit 1
    ;;
esac
export FISSION_ANDROID_ABI
if [[ -n "$IMAGE_ABI" && "$IMAGE_ABI" != "$FISSION_ANDROID_ABI" ]]; then
  printf 'ANDROID_TARGET_TRIPLE=%s requires %s, but ANDROID_SYSTEM_IMAGE=%s.\n' "$TARGET" "$FISSION_ANDROID_ABI" "$SYSTEM_IMAGE" >&2
  exit 1
fi
export ANDROID_TARGET_TRIPLE="$TARGET"

if [[ -z "$API" ]]; then
  for platform in "$ANDROID_HOME"/system-images/android-*; do
    [[ -d "$platform/$IMAGE_TAG/$FISSION_ANDROID_ABI" ]] || continue
    level="${platform##*/android-}"
    if [[ "$level" =~ ^[0-9]+$ ]] && (( level > ${API:-0} )); then
      API="$level"
    fi
  done
fi
if [[ -z "$API" && -z "${ANDROID_AVD_NAME:-}" ]]; then
  printf 'No %s %s emulator image found under %s/system-images.\nInstall one with sdkmanager "system-images;android-35;%s;%s" or set ANDROID_SYSTEM_IMAGE.\n' "$IMAGE_TAG" "$FISSION_ANDROID_ABI" "$ANDROID_HOME" "$IMAGE_TAG" "$FISSION_ANDROID_ABI" >&2
  exit 1
fi
AVD_SUFFIX=Arm64
if [[ "$FISSION_ANDROID_ABI" == x86_64 ]]; then
  AVD_SUFFIX=X86_64
fi
if [[ "$IMAGE_TAG" != google_apis ]]; then
  AVD_SUFFIX="${AVD_SUFFIX}_$IMAGE_TAG"
fi
AVD_NAME="${ANDROID_AVD_NAME:-FissionApi$API$AVD_SUFFIX}"
SYSTEM_IMAGE="system-images;android-$API;$IMAGE_TAG;$FISSION_ANDROID_ABI"
DEVICE_PORT="${ANDROID_TEST_CONTROL_DEVICE_PORT:-48761}"
HOST_PORT="${FISSION_TEST_CONTROL_PORT:-48761}"
HEADLESS="${ANDROID_EMULATOR_HEADLESS:-0}"
RESTART_EMULATOR="${ANDROID_EMULATOR_RESTART:-0}"

for tool in "$ADB" "$EMULATOR_BIN" "$AVDMANAGER"; do
  if [[ ! -x "$tool" ]]; then
    printf 'Required Android tool is missing or not executable: %s\nRun `fission doctor android --project-dir tests/apps/mobile-smoke` for setup help.\n' "$tool" >&2
    exit 1
  fi
done

if ! "$AVDMANAGER" list avd | awk -v name="$AVD_NAME" '$1 == "Name:" && $2 == name { found=1 } END { exit !found }'; then
  if [[ -z "$API" ]]; then
    printf 'No AVD named %s or installed %s %s image. Set ANDROID_SYSTEM_IMAGE to create it.\n' "$AVD_NAME" "$IMAGE_TAG" "$FISSION_ANDROID_ABI" >&2
    exit 1
  fi
  if [[ ! -d "$ANDROID_HOME/system-images/android-$API/$IMAGE_TAG/$FISSION_ANDROID_ABI" ]]; then
    printf 'Android system image is not installed: %s\nInstall it with sdkmanager "%s" or set ANDROID_SYSTEM_IMAGE.\n' "$SYSTEM_IMAGE" "$SYSTEM_IMAGE" >&2
    exit 1
  fi
  echo "no" | "$AVDMANAGER" create avd -n "$AVD_NAME" -k "$SYSTEM_IMAGE" --abi "$IMAGE_TAG/$FISSION_ANDROID_ABI" --device "pixel_5"
fi

# Never install onto a connected phone or restart a different AVD.
running_emulator() {
  local serial name
  while read -r serial; do
    name=$("$ADB" -s "$serial" emu avd name 2>/dev/null | tr -d '\r' | sed -n '1p') || continue
    if [[ "$name" == "$AVD_NAME" ]]; then
      printf '%s\n' "$serial"
      return
    fi
  done < <("$ADB" devices | awk '/^emulator-/ && $2 == "device" {print $1}')
}

wait_for_android_boot() {
  local deadline=$((SECONDS + 180))
  while (( SECONDS < deadline )); do
    SERIAL=$(running_emulator)
    if [[ -n "$SERIAL" ]] &&
       "$ADB" -s "$SERIAL" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r' | grep -q '^1$' &&
       "$ADB" -s "$SERIAL" shell cmd package list packages >/dev/null 2>&1; then
      return
    fi
    sleep 1
  done
  printf 'Emulator %s did not become ready. See %s/build/emulator.log.\n' "$AVD_NAME" "$SCRIPT_DIR" >&2
  exit 1
}

SERIAL=$(running_emulator)
if [[ -n "$SERIAL" && "$RESTART_EMULATOR" == "1" ]]; then
  "$ADB" -s "$SERIAL" emu kill >/dev/null
  deadline=$((SECONDS + 60))
  while "$ADB" devices | awk -v id="$SERIAL" '$1 == id { found=1 } END { exit !found }'; do
    if (( SECONDS >= deadline )); then
      printf 'Emulator %s did not stop.\n' "$SERIAL" >&2
      exit 1
    fi
    sleep 1
  done
  SERIAL=""
fi

if [[ -z "$SERIAL" ]]; then
  EMULATOR_ARGS=(-avd "$AVD_NAME" -gpu "${ANDROID_EMULATOR_GPU:-swiftshader}" -no-audio)
  if [[ "$HEADLESS" == "1" ]]; then
    EMULATOR_ARGS+=(-no-window)
  fi
  printf 'Launching emulator %s (%s)\n' "$AVD_NAME" "$FISSION_ANDROID_ABI"
  mkdir -p "$SCRIPT_DIR/build"
  nohup "$EMULATOR_BIN" "${EMULATOR_ARGS[@]}" >"$SCRIPT_DIR/build/emulator.log" 2>&1 &
  disown || true
else
  printf 'Using existing emulator %s (%s)\n' "$SERIAL" "$AVD_NAME"
fi
wait_for_android_boot
BOOTED_ABI=$("$ADB" -s "$SERIAL" shell getprop ro.product.cpu.abi | tr -d '\r')
if [[ "$BOOTED_ABI" != "$FISSION_ANDROID_ABI" ]]; then
  printf 'AVD %s reports ABI %s, expected %s for %s. Check ANDROID_AVD_NAME and ANDROID_TARGET_TRIPLE.\n' "$AVD_NAME" "$BOOTED_ABI" "$FISSION_ANDROID_ABI" "$TARGET" >&2
  exit 1
fi

APK=$("$SCRIPT_DIR/package-apk.sh")
read -r -a ADB_INSTALL_FLAGS <<< "${ADB_INSTALL_FLAGS:---no-streaming -r}"
"$ADB" -s "$SERIAL" install "${ADB_INSTALL_FLAGS[@]}" "$APK"
"$ADB" -s "$SERIAL" forward "tcp:$HOST_PORT" "tcp:$DEVICE_PORT"
"$ADB" -s "$SERIAL" shell am start -n ai.worka.fission.mobile.smoke/rs.fission.runtime.FissionActivity >/dev/null
printf 'APK=%s\n' "$APK"
