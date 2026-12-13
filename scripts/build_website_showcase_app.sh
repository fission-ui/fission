#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
ROOT_DIR=$(cd -- "$SCRIPT_DIR/.." && pwd)
SHOWCASE_DIR="$ROOT_DIR/website/showcase/platforms/web"
DESTINATION="${1:-$ROOT_DIR/website/generated-assets/showcase-app}"
PROFILE="${FISSION_WEB_PROFILE:-release}"

PKG="$DESTINATION/pkg"
output="$PKG"
# wasm-bindgen does not remove snippets from earlier wasm-pack builds. Keep
# the previous generated package outside the published tree on this migration.
if [[ -f "$PKG/example_showcase.js" && -f "$PKG/package.json" ]] &&
  grep -Eq '"name":[[:space:]]*"example-showcase"' "$PKG/package.json"; then
  target_dir=${CARGO_TARGET_DIR:-"$ROOT_DIR/target"}
  mkdir -p "$target_dir"
  previous=$(mktemp -d "$target_dir/legacy-showcase.XXXXXXXX")
  output="$previous/new"
fi
FISSION_WEB_PROFILE="$PROFILE" "$SHOWCASE_DIR/build-wasm.sh" "$output"
test -s "$output/example_showcase.js"
test -s "$output/example_showcase_bg.wasm"
if [[ "$output" != "$PKG" ]]; then
  mv "$PKG" "$previous/pkg"
  echo "Saved the previous wasm-pack output in $previous/pkg"
  mv "$output" "$PKG"
fi

mkdir -p "$DESTINATION/sqlite"
for asset in sqlite3.mjs sqlite3.wasm sqlite3-opfs-async-proxy.js fission-sqlite.mjs fission-sqlite-worker.mjs NOTICE.txt; do
  cp "$ROOT_DIR/crates/core/fission-store-sqlite/assets/web/$asset" "$DESTINATION/sqlite/"
done
cp "$SHOWCASE_DIR/index.html" "$DESTINATION/index.html"
cp "$SHOWCASE_DIR/bootstrap.mjs" "$DESTINATION/bootstrap.mjs"
cp "$ROOT_DIR/website/site/assets/img/fission-mark.svg" "$DESTINATION/fission-mark.svg"

echo "Staged the showcase app at $DESTINATION"
