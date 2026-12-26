#!/bin/bash
# Install build/Kanmli.app into ~/Library/Input Methods and register it as an input source.
# Run scripts/build.sh first (or pass --build).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
[ "${1:-}" = "--build" ] && "$ROOT/scripts/build.sh"
SRC="$ROOT/build/Kanmli.app"
DEST_DIR="$HOME/Library/Input Methods"
DEST="$DEST_DIR/Kanmli.app"
[ -d "$SRC" ] || { echo "no $SRC: run scripts/build.sh first"; exit 1; }

# A running copy keeps the old code and may still hold user files open: stop it first so the backup
# is consistent (macOS starts the new one on the next key).
if pkill -x -u "$(id -u)" Kanmli 2>/dev/null; then
  for _ in $(seq 1 20); do
    pgrep -x -u "$(id -u)" Kanmli >/dev/null 2>&1 || break
    sleep 0.1
  done
fi

# Keep a copy of the learned words (and the base profile and score) before an upgrade. The last 10
# copies are kept, together with the ones Kanmli makes before changing the base.
USER_DATA="$HOME/Library/Application Support/Kanmli/user"
if [ -d "$USER_DATA" ] && [ -n "$(find "$USER_DATA" -mindepth 1 -maxdepth 1 ! -name 'compact.lock' ! -name '*.tmp*' ! -name '.DS_Store' -print -quit 2>/dev/null)" ]; then
  BACKUPS="$HOME/Library/Application Support/Kanmli/backups"
  mkdir -p -m 700 "$BACKUPS"
  STAMP="$(date +%Y%m%d-%H%M%S)"
  DEST_BACKUP="$BACKUPS/user-$STAMP"
  suffix=2
  while [ -e "$DEST_BACKUP" ]; do
    DEST_BACKUP="$BACKUPS/user-$STAMP-$suffix"
    suffix=$((suffix + 1))
  done
  mkdir -p -m 700 "$DEST_BACKUP"
  find "$USER_DATA" -mindepth 1 -maxdepth 1 ! -name 'compact.lock' ! -name '*.tmp*' ! -name '.DS_Store' -exec cp -R {} "$DEST_BACKUP/" \;
  OLD_BACKUPS=()
  while IFS= read -r -d '' d; do OLD_BACKUPS+=("$d"); done < <(find "$BACKUPS" -mindepth 1 -maxdepth 1 -type d -name 'user-*' -print0 | sort -z)
  if [ "${#OLD_BACKUPS[@]}" -gt 10 ]; then
    DROP=$(( ${#OLD_BACKUPS[@]} - 10 ))
    for ((i = 0; i < DROP; i++)); do rm -rf "${OLD_BACKUPS[$i]}"; done
  fi
  echo "backed up learned words to $BACKUPS"
fi

mkdir -p "$DEST_DIR"
rm -rf "$DEST"
ditto "$SRC" "$DEST"
echo "installed $DEST"

# The first time: copy the learned words and settings of a build from before version 0.4, if there
# is one (the old folder is only read).
"$DEST/Contents/MacOS/Kanmli" --migrate
"$DEST/Contents/MacOS/Kanmli" --register
cat <<'MSG'

If Kanmli is not in the keyboard menu yet:
  System Settings → Keyboard → Text Input → Input Sources → Edit… → + → Arabic → Kanmli → Add.
If it is listed but typing does nothing, log out and back in once.
Learned words are kept in ~/Library/Application Support/Kanmli/.
MSG
