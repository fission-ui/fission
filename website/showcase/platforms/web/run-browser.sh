#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)
cd "$ROOT"
FISSION_WEB_PROFILE="${FISSION_WEB_PROFILE:-dev}" ./scripts/build_website_showcase_app.sh
PORT="${FISSION_WEB_PORT:-8123}"
printf 'Preview: http://127.0.0.1:%s/showcase-app/?example=counter\n' "$PORT"
exec python3 scripts/serve_website_qa.py --directory website/generated-assets --port "$PORT"
