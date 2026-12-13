#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT_DIR/scripts/lib/live_fixture.sh"
fixture_prepare inbox
fixture_launch

# --- E2E Test Flow ---
echo ""
echo "=== Running Inbox E2E tests ==="

cmd '{"cmd":"Pump"}'
sleep 2

echo "1. Initial state"
shot "01_initial"

echo "2. Click first email"
cmd '{"cmd":"TapText","text":"Quarterly planning sync"}'
cmd '{"cmd":"Pump"}'
shot "02_email_selected"

echo "3. Click Compose"
cmd '{"cmd":"TapText","text":"Compose"}'
cmd '{"cmd":"Pump"}'
shot "03_compose"

echo "4. Close compose (tap elsewhere)"
cmd '{"cmd":"Tap","x":10,"y":10}'
cmd '{"cmd":"Pump"}'
shot "04_compose_closed"

echo "5. Click Filters"
cmd '{"cmd":"TapText","text":"Filters"}'
cmd '{"cmd":"Pump"}'
shot "05_filters"

# Layout check
echo ""
echo "=== Layout integrity check ==="
cmd '{"cmd":"GetText"}' | python3 -c "
import sys,json
items=json.load(sys.stdin).get('items',[])
broken=[t for t in items if (t['width']<1 or t['height']<3) and t['text'].strip()]
print(f'Total items: {len(items)}')
print(f'Broken items: {len(broken)}')
for b in broken:
    print(f'  {b[\"width\"]:.0f}x{b[\"height\"]:.0f} \"{b[\"text\"]}\"')
"

# Quit
cmd '{"cmd":"Quit"}'
wait "$fixture_pid"
fixture_pid=

echo ""
echo "=== Captured screenshots ==="
find "$SCREENSHOT_DIR" -maxdepth 1 -type f -name '*.png' | sort | while read -r f; do
  echo "  $(basename "$f") ($(du -k "$f" | cut -f1)KB)"
done
echo ""
echo "Done. Review screenshots in $SCREENSHOT_DIR/"
