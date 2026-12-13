#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
ROOT_DIR=$(cd -- "$SCRIPT_DIR/../../../.." && pwd)
TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT_DIR/target}
PROFILE=${FISSION_WEB_PROFILE:-dev}
BINDGEN=${WASM_BINDGEN:-wasm-bindgen}
case "$PROFILE" in
  release) output=release ;;
  dev) output=debug ;;
  *) echo "FISSION_WEB_PROFILE must be dev or release" >&2; exit 2 ;;
esac

# Use the same CLI and Cargo.lock as the tutorial previews. Pass the target
# explicitly so installations with a Cargo config override use the same path.
"$BINDGEN" --version
cargo build --manifest-path "$ROOT_DIR/Cargo.toml" --locked --lib -p example-showcase \
  --profile "$PROFILE" --target wasm32-unknown-unknown --target-dir "$TARGET_DIR"
"$BINDGEN" --target web --out-dir "${1:-$SCRIPT_DIR/pkg}" \
  "$TARGET_DIR/wasm32-unknown-unknown/$output/example_showcase.wasm"
