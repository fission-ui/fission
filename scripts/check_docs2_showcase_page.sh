#!/usr/bin/env bash
set -euo pipefail

site_root=${1:?usage: check_docs2_showcase_page.sh <generated-site-root>}
home_page="$site_root/index.html"
showcase_page="$site_root/showcase/index.html"
showcase_app="$site_root/showcase-app/index.html"

test -f "$home_page"
test -f "$showcase_page"
test -f "$showcase_app"
test -s "$site_root/showcase-app/fission-mark.svg"
test -f "$site_root/showcase-app/sqlite/sqlite3.wasm"
test -f "$site_root/showcase-app/sqlite/fission-sqlite-worker.mjs"
test -s "$site_root/showcase-app/pkg/example_showcase.js"
test -s "$site_root/showcase-app/pkg/example_showcase_bg.wasm"
if compgen -G "$site_root/showcase-app/pkg/snippets/*-gallery-*" >/dev/null; then
  echo "Remove stale gallery snippets from the generated Showcase package." >&2
  exit 1
fi

require() {
  local file=$1
  local text=$2
  if ! grep -Fq -- "$text" "$file"; then
    echo "missing expected showcase markup in $file: $text" >&2
    exit 1
  fi
}

require "$home_page" 'Try Fission in the browser'
require "$showcase_page" '<title>Try Fission in your browser — Rust app showcase</title>'
require "$showcase_page" 'src="/showcase-app/?fission_renderer=canvas2d-software"'
require "$showcase_page" 'data-fission-semantics="site-showcase-frame"'
for project in counter todo-design-system product-browser interactive-canvas store-sqlite custom-title-bar field-inspector; do
  detail="$site_root/showcase/$project/index.html"
  require "$detail" "example=$project"
  require "$detail" "cargo run --manifest-path examples/$project/Cargo.toml"
  require "$detail" "https://github.com/fission-ui/fission/tree/main/examples/$project"
  if [[ $(grep -o '<iframe ' "$detail" | wc -l) -ne 1 ]]; then
    echo "$project must embed exactly one app" >&2
    exit 1
  fi
  require "$detail" 'data-fission-semantics="site-disclosure:example-details"'
done
require "$showcase_page" '"@type":"WebApplication"'
require "$site_root/site.css" 'grid-template-columns: minmax(0, 1fr);'
require "$site_root/site.css" 'grid-template-rows: auto minmax(0, 1fr);'
require "$site_root/site.css" 'data-fission-semantics="site-showcase-frame"'
