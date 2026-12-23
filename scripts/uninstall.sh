#!/bin/bash
# Remove Kanmli from the input sources and delete the app.
# Learned words stay in ~/Library/Application Support/Kanmli unless you pass --purge.
set -euo pipefail
PURGE=0
case "${1:-}" in
  "") ;;
  --purge) PURGE=1 ;;
  -h|--help) sed -n '2,3p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
  *) echo "unknown option: $1 (expected --purge)" >&2; exit 1 ;;
esac
[ $# -le 1 ] || { echo "too many arguments" >&2; exit 1; }
DEST="$HOME/Library/Input Methods/Kanmli.app"
if [ -x "$DEST/Contents/MacOS/Kanmli" ]; then
  "$DEST/Contents/MacOS/Kanmli" --disable || true
fi
if pkill -x -u "$(id -u)" Kanmli 2>/dev/null; then
  for _ in $(seq 1 20); do
    pgrep -x -u "$(id -u)" Kanmli >/dev/null 2>&1 || break
    sleep 0.1
  done
fi
rm -rf "$DEST"
echo "removed $DEST"
if [ "$PURGE" -eq 1 ]; then
  rm -rf "$HOME/Library/Application Support/Kanmli"
  rm -f "$HOME/Library/Logs/Kanmli.log" "$HOME/Library/Logs/Kanmli.log.1"
  defaults delete org.kanmli.inputmethod.Kanmli 2>/dev/null || true
  echo "removed learned words, logs and settings"
else
  echo "kept learned words in ~/Library/Application Support/Kanmli (scripts/uninstall.sh --purge deletes them)"
fi
echo "If Kanmli still shows in the keyboard menu, remove it in System Settings → Keyboard → Text Input → Edit…, or log out and in."
