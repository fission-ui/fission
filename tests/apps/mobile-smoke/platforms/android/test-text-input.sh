#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname "${BASH_SOURCE[0]}")" && pwd)
serial=${1:-}
if [[ ! "$serial" =~ ^emulator-[0-9]+$ ]]; then
  echo "Usage: bash test-text-input.sh emulator-<port>" >&2
  exit 2
fi

device=(adb -s "$serial")
FISSION_ANDROID_ABI=$("${device[@]}" shell getprop ro.product.cpu.abi | tr -d '\r')
export FISSION_ANDROID_ABI
gradle -p "$SCRIPT_DIR" :app:assembleDebugAndroidTest
"${device[@]}" install --no-streaming -r \
  "$SCRIPT_DIR/app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk"

# am instrument can exit zero even if Android killed the target process.
result=$("${device[@]}" shell am instrument -w -r \
  ai.worka.fission.mobile.smoke.test/rs.fission.runtime.TextInputProbe | tr -d '\r')
printf '%s\n' "$result"
grep -q '^INSTRUMENTATION_CODE: -1$' <<<"$result"
grep -q 'Android TextInput passed on API ' <<<"$result"

# A missing or silently skipped anchor is a failure even if editing survived.
# Match this instrumentation process only; never clear another app's log.
pid=$(sed -n 's/^.*Android TextInput passed on API [0-9]* pid=\([0-9][0-9]*\)$/\1/p' <<<"$result")
[[ "$pid" =~ ^[0-9]+$ ]]
read_events() {
  "${device[@]}" shell logcat -b main -d -v threadtime -s RustStdoutStderr:I \
    | tr -d '\r' | awk -v pid="$pid" \
      '$3 == pid && /Fission Android text:|Fission ignored invalid platform text state/'
}

# adb can lose the log stream as instrumentation tears down the app. Retry
# the read only; never rerun a failed test or accept a partial transcript.
for attempt in 1 2 3; do
  if events=$(read_events) && [[ -n "$events" ]]; then
    break
  fi
  if [[ "$attempt" == 3 ]]; then
    echo "Missing Android text diagnostics for test PID $pid" >&2
    exit 1
  fi
  sleep 1
done
printf '%s\n' "$events"
grep -q 'Fission Android text: cursor anchor published' <<<"$events"
if grep -Eq 'view update failed|invalid platform text state' <<<"$events"; then
  exit 1
fi
