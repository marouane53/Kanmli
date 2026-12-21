#!/bin/bash
# Build Kanmli for Fcitx5 and install it: the addon, the model and the word list.
#
#   linux/scripts/install.sh              build, install (sudo is asked for), restart Fcitx5
#   linux/scripts/install.sh --enable     also add Kanmli to your Fcitx5 input methods
#   linux/scripts/install.sh --no-restart do not restart Fcitx5
#
# DESTDIR=/some/folder installs into that folder, without sudo (to look at the files).
# Needs: fcitx5, cmake, a C++ compiler, Rust (rustup), curl.
set -euo pipefail
ROOT="$(cd "$(dirname "$(readlink -f "$0")")/../.." && pwd)"
BUILD="$ROOT/build/linux"
ENABLE=0
RESTART=1
for arg in "$@"; do
  case "$arg" in
    --enable) ENABLE=1 ;;
    --no-restart) RESTART=0 ;;
    *) echo "unknown option: $arg"; exit 2 ;;
  esac
done

echo "== model"
"$ROOT/scripts/fetch-model.sh"

echo "== build"
cmake -S "$ROOT/linux" -B "$BUILD" -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr
cmake --build "$BUILD"

echo "== install"
if [ -n "${DESTDIR:-}" ]; then
  cmake --install "$BUILD"
else
  sudo cmake --install "$BUILD"
fi

# Add Kanmli to the first input method group of the user's profile. Fcitx5 writes this file when it
# stops, so it is stopped first. The old profile is kept next to it.
enable_in_profile() {
  local profile="${XDG_CONFIG_HOME:-$HOME/.config}/fcitx5/profile"
  if [ ! -f "$profile" ]; then
    echo "no $profile yet: start Fcitx5 once, then run this again with --enable"
    return
  fi
  if grep -q '^Name=kanmli$' "$profile"; then
    echo "Kanmli is already in $profile"
    return
  fi
  local n
  n="$(grep -c '^\[Groups/0/Items/' "$profile")"
  cp "$profile" "$profile.before-kanmli"
  # The new item goes right after the last item of group 0, before the next section.
  awk -v n="$n" '
    /^\[/ && in_items && !done { print "[Groups/0/Items/" n "]\nName=kanmli\nLayout=\n"; done = 1 }
    /^\[Groups\/0\/Items\// { in_items = 1 }
    { print }
    END { if (!done) print "\n[Groups/0/Items/" n "]\nName=kanmli\nLayout=" }
  ' "$profile.before-kanmli" > "$profile"
  echo "Kanmli added to $profile (the old one is $profile.before-kanmli)"
}

if [ -n "${DESTDIR:-}" ]; then
  echo "== installed into $DESTDIR; Fcitx5 is not touched"
  exit 0
fi

if [ "$RESTART" = 1 ]; then
  echo "== restart Fcitx5"
  if systemctl --user cat omarchy-fcitx5.service >/dev/null 2>&1; then
    [ "$ENABLE" = 1 ] && systemctl --user stop omarchy-fcitx5.service
    [ "$ENABLE" = 1 ] && enable_in_profile
    systemctl --user restart omarchy-fcitx5.service
  else
    [ "$ENABLE" = 1 ] && { pkill -x fcitx5 || true; sleep 1; enable_in_profile; }
    nohup fcitx5 -d >/dev/null 2>&1 || true
  fi
elif [ "$ENABLE" = 1 ]; then
  echo "--enable needs Fcitx5 to stop and start: run without --no-restart"
fi
echo "== Kanmli installed. Switch input methods with Ctrl+Space."
