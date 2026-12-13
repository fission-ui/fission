#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT_DIR/scripts/lib/live_fixture.sh"
fixture_prepare fission-editor
fixture_launch "$TEST_DIR"

# --- E2E Test Flow ---
echo ""
echo "=== Running E2E tests ==="

cmd '{"cmd":"Pump"}'
sleep 2

echo "1. Initial state"
shot "01_initial"

echo "2. Show project files"
cmd '{"cmd":"Pump"}'
shot "02_project_files"

echo "3. Open Cargo.toml"
cmd '{"cmd":"TapText","text":"Cargo.toml"}'
cmd '{"cmd":"Pump"}'
shot "03_file_open"

echo "4. Command palette (Ctrl+Shift+P)"
cmd '{"cmd":"PressKey","key":"P","modifiers":5}'
cmd '{"cmd":"Pump"}'
sleep 0.5
shot "04_command_palette"
cmd '{"cmd":"Tap","x":10,"y":10}'
cmd '{"cmd":"Pump"}'

echo "5. Save (Ctrl+S)"
cmd '{"cmd":"PressKey","key":"s","modifiers":4}'
cmd '{"cmd":"Pump"}'
shot "05_after_save"

echo "6. Switch to Search"
cmd '{"cmd":"Tap","x":25,"y":65}'
cmd '{"cmd":"Pump"}'
shot "06_search_panel"

echo "7. Switch to Git"
cmd '{"cmd":"Tap","x":25,"y":112}'
cmd '{"cmd":"Pump"}'
shot "07_git_panel"

echo "8. Back to Explorer"
cmd '{"cmd":"Tap","x":25,"y":18}'
cmd '{"cmd":"Pump"}'
shot "08_explorer"

echo "9. Toggle terminal (Ctrl+\`)"
cmd '{"cmd":"PressKey","key":"`","modifiers":4}'
cmd '{"cmd":"Pump"}'
shot "09_terminal_hidden"
cmd '{"cmd":"PressKey","key":"`","modifiers":4}'
cmd '{"cmd":"Pump"}'
shot "10_terminal_shown"

echo "10. PROBLEMS tab"
cmd '{"cmd":"TapText","text":"PROBLEMS"}'
cmd '{"cmd":"Pump"}'
shot "11_problems"

echo "11. Open a Rust file for syntax highlight test"
# Make sure we're on Explorer
cmd '{"cmd":"PressKey","key":"P","modifiers":5}'
cmd '{"cmd":"Pump"}'
sleep 0.3
# Type "Show Explorer" and tap it
cmd '{"cmd":"TapText","text":"Show Explorer"}'
cmd '{"cmd":"Pump"}'
sleep 0.5
# Open the fixture source, not a file from the checkout.
cmd '{"cmd":"TapText","text":"src"}'
cmd '{"cmd":"Pump"}'
sleep 0.3
cmd '{"cmd":"TapText","text":"main.rs"}'
cmd '{"cmd":"Pump"}'
sleep 0.5
shot "12_rust_syntax"

# Check for broken items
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
