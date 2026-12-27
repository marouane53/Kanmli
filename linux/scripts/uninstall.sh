#!/bin/bash
# Remove Kanmli for Fcitx5: the addon, the model, the word list and kanmli-ctl.
#
#   linux/scripts/uninstall.sh              remove the files (sudo is asked for), restart Fcitx5
#   linux/scripts/uninstall.sh --profile    also take Kanmli out of your Fcitx5 input methods
#   linux/scripts/uninstall.sh --purge      also delete your learned words and settings (asks first;
#                                           the Fcitx5 entry stays unless you add --profile)
#   linux/scripts/uninstall.sh --no-restart remove the files only: Fcitx5 is not stopped or started
#
# Installed with the package? The files are left to pacman (sudo pacman -Rns kanmli-fcitx5-git),
# but --profile and --purge still work.
# PREFIX=/usr is where install.sh puts the files. DESTDIR=/some/folder removes from that folder
# only, without sudo and without touching your profile, settings or Fcitx5.
set -euo pipefail
PREFIX="${PREFIX:-/usr}"
PROFILE=0
PURGE=0
RESTART=1
for arg in "$@"; do
  case "$arg" in
    --profile) PROFILE=1 ;;
    --purge) PURGE=1 ;;
    --no-restart) RESTART=0 ;;
    *) echo "unknown option: $arg"; exit 2 ;;
  esac
done
if [ "$(id -u)" = 0 ] && [ -z "${DESTDIR:-}" ]; then
  echo "run this without sudo: it asks for sudo itself, and your profile and data are your own"
  exit 2
fi
if [ "$RESTART" = 0 ] && { [ "$PROFILE" = 1 ] || [ "$PURGE" = 1 ]; }; then
  echo "--profile and --purge need Fcitx5 to stop: run without --no-restart"
  exit 2
fi

FILES=(
  "$PREFIX/bin/kanmli-ctl"
  "$PREFIX/share/fcitx5/addon/kanmli.conf"
  "$PREFIX/share/fcitx5/inputmethod/kanmli.conf"
  "$PREFIX/share/kanmli/type3arabi.dat"
  "$PREFIX/share/kanmli/default-words.tsv"
)
# The addon is in the Fcitx5 addon folder of the system: lib on Arch, lib64 on Fedora,
# lib/<architecture> on Debian.
for f in "${DESTDIR:-}$PREFIX"/{lib,lib64,lib/*}/fcitx5/libkanmli.so; do
  if [ "$f" -ef "${DESTDIR:-}${FILES[-1]}" ]; then continue; fi   # lib64 is a link to lib on Arch
  if [ -e "$f" ] || [ -L "$f" ]; then FILES+=("${f#"${DESTDIR:-}"}"); fi
done
DATA="${KANMLI_HOME:-${XDG_DATA_HOME:-$HOME/.local/share}/kanmli}"
while [ "${#DATA}" -gt 1 ] && [ "${DATA%/}" != "$DATA" ]; do DATA="${DATA%/}"; done
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
UID_NOW="$(id -u)"
REMOVED=0
OWNED=0


fcitx5_running() {
  pgrep -u "$UID_NOW" -x fcitx5 >/dev/null 2>&1
}

# True if the Omarchy service runs Fcitx5 for this user.
service_active() {
  systemctl --user cat omarchy-fcitx5.service >/dev/null 2>&1 \
    && systemctl --user is-active --quiet omarchy-fcitx5.service
}

WAS_RUNNING=0
STOPPED_SERVICE=0
stop_fcitx5() {
  if service_active; then
    WAS_RUNNING=1
    STOPPED_SERVICE=1
    systemctl --user stop omarchy-fcitx5.service
  fi
  if fcitx5_running; then
    WAS_RUNNING=1
    pkill -u "$UID_NOW" -x fcitx5 || true
  fi
  for _ in 1 2 3 4 5 6 7 8 9 10; do fcitx5_running || break; sleep 0.5; done
  if fcitx5_running; then
    echo "Fcitx5 did not stop: nothing changed in your profile or data. Stop it, then run this again."
    return 1
  fi
}

# Start Fcitx5 again, but only if it ran before.
start_fcitx5() {
  if [ "$WAS_RUNNING" != 1 ]; then return; fi
  if [ "$STOPPED_SERVICE" = 1 ]; then
    systemctl --user start omarchy-fcitx5.service
  else
    fcitx5 -d -r >/dev/null 2>&1 || echo "could not start Fcitx5: start it yourself"
  fi
}

# Delete every item named kanmli from the profile and number the others again, so that no gap is
# left. If Kanmli was the default input method, the key goes too (Fcitx5 then picks the first one).
remove_from_profile() {
  local profile="$CONFIG_HOME/fcitx5/profile" tmp
  if [ ! -f "$profile" ]; then
    echo "no $profile"
    return
  fi
  if ! tr -d '\r' < "$profile" | grep -q '^Name=kanmli$'; then
    echo "Kanmli is not in $profile"
    return
  fi
  tmp="$(mktemp "$profile.new.XXXXXX")"
  tr -d '\r' < "$profile" | awk '
    function flush(   i) {
      if (head == "") return
      if (isitem && name == "kanmli") { head = ""; n = 0; return }
      if (isitem) {
        sub(/Items\/[0-9]+\]$/, "Items/" count[grp]++ "]", head)
      }
      print head
      for (i = 1; i <= n; i++) print body[i]
      head = ""; n = 0
    }
    /^\[/ {
      flush()
      head = $0; isitem = 0; name = ""
      if ($0 ~ /^\[Groups\/[0-9]+\/Items\/[0-9]+\]$/) {
        isitem = 1
        grp = $0; sub(/^\[Groups\//, "", grp); sub(/\/.*/, "", grp)
      }
      next
    }
    head == "" { print; next }
    $0 == "DefaultIM=kanmli" { next }
    { body[++n] = $0; if ($0 ~ /^Name=/) name = substr($0, 6) }
    END { flush() }
  ' > "$tmp" || { rm -f "$tmp"; echo "could not rewrite $profile: it is unchanged"; return 1; }
  if cmp -s "$tmp" <(tr -d '\r' < "$profile"); then
    rm -f "$tmp"
    echo "Kanmli is not in $profile"
    return
  fi
  cp -p "$profile" "$profile.before-uninstall"
  chmod --reference="$profile" "$tmp"
  mv "$tmp" "$profile"
  REMOVED=1
  echo "Kanmli removed from $profile (the old one is $profile.before-uninstall)"
}

purge_data() {
  local conf="$CONFIG_HOME/fcitx5/conf/kanmli.conf" real
  case "$DATA" in
    /*/kanmli) ;;
    *) echo "$DATA is not an absolute path that ends in /kanmli: not deleted"; return ;;
  esac
  real="$(readlink -m -- "$DATA")" || { echo "could not resolve $DATA: not deleted"; return; }
  case "$real" in
    /*/kanmli) ;;
    *) echo "$DATA leads to $real, which does not end in /kanmli: not deleted"; return ;;
  esac
  if [ ! -e "$real" ] && [ ! -L "$DATA" ] && [ ! -e "$conf" ]; then
    echo "no Kanmli data or settings to delete"
    return
  fi
  echo "this deletes your learned words (and the debug log) and settings:"
  echo "  $real"
  echo "  $conf"
  if [ ! -t 0 ]; then echo "no terminal to ask: not deleted"; return; fi
  read -r -p "type yes to delete them: " answer || answer=""
  if [ "$answer" = yes ]; then
    rm -rf -- "$real"
    if [ -L "$DATA" ]; then rm -f -- "$DATA"; fi
    rm -f -- "$conf"
    echo "deleted"
    REMOVED=1
  else
    echo "kept"
  fi
}

remove_files() {
  echo "== remove files"
  EXISTING=()
  for f in "${FILES[@]}"; do
    if [ -e "${DESTDIR:-}$f" ] || [ -L "${DESTDIR:-}$f" ]; then EXISTING+=("${DESTDIR:-}$f"); fi
  done

  # Files that a package owns are left to pacman.
  if [ -z "${DESTDIR:-}" ] && command -v pacman >/dev/null 2>&1; then
    for f in "${EXISTING[@]}"; do
      if pacman -Qo "$f" >/dev/null 2>&1; then OWNED=1; fi
    done
  fi

  if [ "$OWNED" = 1 ]; then
    echo "pacman owns these files: left in place. Run: sudo pacman -Rns kanmli-fcitx5-git"
  elif [ "${#EXISTING[@]}" = 0 ]; then
    echo "no Kanmli files under ${DESTDIR:-}$PREFIX"
  else
    printf 'remove %s\n' "${EXISTING[@]}"
    REMOVED=1
    need_sudo=0
    if [ -z "${DESTDIR:-}" ]; then
      for f in "${EXISTING[@]}"; do
        if [ ! -w "$(dirname "$f")" ]; then need_sudo=1; fi
      done
    fi
    if [ "$need_sudo" = 1 ]; then
      sudo rm -f -- "${EXISTING[@]}"
      sudo rmdir --ignore-fail-on-non-empty "$PREFIX/share/kanmli" 2>/dev/null || true
    else
      rm -f -- "${EXISTING[@]}"
      rmdir --ignore-fail-on-non-empty "${DESTDIR:-}$PREFIX/share/kanmli" 2>/dev/null || true
    fi
  fi
}

if [ -n "${DESTDIR:-}" ]; then
  if [ "$PROFILE" = 1 ] || [ "$PURGE" = 1 ]; then
    echo "--profile and --purge do not work with DESTDIR"
    exit 2
  fi
  remove_files
  echo "== removed from $DESTDIR; your profile, data and Fcitx5 are not touched"
  exit 0
fi

if [ "$RESTART" = 1 ]; then
  # Fcitx5 stops first, so that it never runs with its addon gone and never rewrites the profile.
  echo "== stop Fcitx5"
  stop_fcitx5 || { start_fcitx5; exit 1; }
  trap start_fcitx5 EXIT
else
  echo "Fcitx5 is left as it is: restart it yourself"
fi
remove_files
if [ "$PROFILE" = 1 ]; then remove_from_profile; fi
if [ "$PURGE" = 1 ]; then purge_data; fi
if [ "$OWNED" = 1 ] && [ "$REMOVED" = 0 ]; then
  echo "== nothing removed: pacman owns the files"
  exit 1
fi
if [ "$REMOVED" = 1 ]; then echo "== Kanmli removed."; else echo "== done: nothing was removed."; fi
