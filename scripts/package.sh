#!/bin/bash
# Build a zip of Kanmli that someone else can install.
#
#   scripts/package.sh [--out FOLDER]                      the public release: dist/Kanmli-<version>.zip
#   scripts/package.sh PROFILE.kanmli [--out FOLDER]       a copy with your writing profile as its base:
#                                                          dist/Kanmli-<version>-<profile name>.zip
#
# The public release holds the app with the default word list (data/default-words.tsv) and nothing
# personal. PROFILE is a file saved with "Save my writing…" in the Kanmli menu: read its listing first
# (it is saved next to it), because every entry in it goes to whoever gets the zip. Nothing else of
# yours is packaged: no learned words, no score, no settings.
#
# The zip holds Kanmli.app (the model inside, ad-hoc signed), an install script, INSTALL.txt with the
# steps for an app that is not notarised, the licence notices, and for a profile its listing. The app is
# universal (Apple silicon + Intel) when the Rust toolchain has the x86_64-apple-darwin target;
# otherwise Apple silicon only (rustup target add x86_64-apple-darwin --toolchain <core/rust-toolchain.toml>).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PROFILE=""
OUT="$ROOT/dist"
while [ $# -gt 0 ]; do
  case "$1" in
    --out)
      [ $# -ge 2 ] || { echo "--out requires a directory"; exit 1; }
      OUT="$2"; shift 2 ;;
    -h|--help) sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *)
      if [ -z "$PROFILE" ] && [ -f "$1" ]; then PROFILE="$1"
      elif [ -n "$PROFILE" ] && [ ! -f "$1" ]; then OUT="$1"
      else echo "no such profile file: $1"; exit 1; fi
      shift ;;
  esac
done
TOOLCHAIN="${KANMLI_TOOLCHAIN:-}"
CARGO=(cargo)
[ -n "$TOOLCHAIN" ] && CARGO+=("$TOOLCHAIN")
if [ -n "$TOOLCHAIN" ]; then
  TOOLCHAIN_NAME="${TOOLCHAIN#+}"
else
  TOOLCHAIN_NAME="$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$ROOT/core/rust-toolchain.toml")"
fi
PKG_BUILD="$ROOT/build/package"
APP="$PKG_BUILD/Kanmli.app"
TOOL="$ROOT/build/rust/release/kanmli-profile"

(cd "$ROOT/core" && CARGO_TARGET_DIR="$ROOT/build/rust" "${CARGO[@]}" build -q --release --locked --bin kanmli-profile)
if [ -n "$PROFILE" ]; then
  echo "== checking the profile"
  "$TOOL" check "$PROFILE"
fi

ARCHS="arm64"
if rustup target list --installed --toolchain "$TOOLCHAIN_NAME" 2>/dev/null | grep -qx x86_64-apple-darwin; then
  ARCHS="arm64 x86_64"
else
  echo "note: Apple silicon only. The Intel (x86_64) Rust target is not installed for $TOOLCHAIN_NAME;"
  echo "      'rustup target add x86_64-apple-darwin --toolchain $TOOLCHAIN_NAME' (a download) makes the next package universal."
fi
KANMLI_BUILD="$PKG_BUILD" KANMLI_ARCHS="$ARCHS" "$ROOT/scripts/build.sh" | grep -E "^==|built|rows"

if [ -n "$PROFILE" ]; then
  echo "== putting the profile inside as the base"
  "$TOOL" normalize "$PROFILE" "$APP/Contents/Resources/base.kanmli"
  codesign --force --sign - --timestamp=none "$APP"
  codesign --verify "$APP"
fi

VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP/Contents/Info.plist")"
STAGE="$PKG_BUILD/stage"
DIR="$STAGE/Kanmli"
rm -rf "$STAGE"
mkdir -p "$DIR/Licenses"
ditto "$APP" "$DIR/Kanmli.app"
if [ -n "$PROFILE" ]; then
  "$TOOL" listing "$APP/Contents/Resources/base.kanmli" "$DIR/Writing profile - listing.txt" \
    --model "$APP/Contents/Resources/type3arabi.dat" --shared
fi
cp "$ROOT/LICENSE" "$DIR/Licenses/LICENSE-Apache-2.0.txt"
cp "$ROOT/NOTICE" "$DIR/Licenses/NOTICE.txt"
for f in LICENSE NOTICE.md COPYRIGHT.md DATASETS.md; do
  cp "$ROOT/vendor/type3arabi-1.1.5/$f" "$DIR/Licenses/type3arabi-$f"
done
cp "$ROOT/vendor/patches/kanmli-engine.patch" "$DIR/Licenses/type3arabi-changes-by-kanmli.patch"
if [ "$ARCHS" = "arm64" ]; then MACS="Macs with Apple silicon (M1 or later)"; else MACS="Macs with Apple silicon or Intel"; fi

cat > "$DIR/install.sh" <<'EOF'
#!/bin/bash
# Install Kanmli for this user: copy it to ~/Library/Input Methods and register it.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
SRC="$HERE/Kanmli.app"
DEST_DIR="$HOME/Library/Input Methods"
DEST="$DEST_DIR/Kanmli.app"
[ -d "$SRC" ] || { echo "Kanmli.app is not next to install.sh"; exit 1; }
mkdir -p "$DEST_DIR"
if pkill -x -u "$(id -u)" Kanmli 2>/dev/null; then
  for _ in $(seq 1 20); do
    pgrep -x -u "$(id -u)" Kanmli >/dev/null 2>&1 || break
    sleep 0.1
  done
fi
rm -rf "$DEST"
ditto "$SRC" "$DEST"
# This copy is not notarised by Apple, and macOS refuses to start a downloaded app that is not.
# Remove the "downloaded from the internet" mark from this app only.
xattr -dr com.apple.quarantine "$DEST" 2>/dev/null || true
"$DEST/Contents/MacOS/Kanmli" --migrate
"$DEST/Contents/MacOS/Kanmli" --register
echo "Installed $DEST"
echo "If Kanmli is not in the input menu: System Settings > Keyboard > Text Input > Input Sources > Edit... > + > Arabic > Kanmli > Add."
EOF
chmod +x "$DIR/install.sh"

if [ -n "$PROFILE" ]; then
  BASE_NOTE="This copy comes with a writing profile as its base: the spellings and words of the person who sent it
(listed in \"Writing profile - listing.txt\"). What you choose yourself goes on top of it and never
changes it."
else
  BASE_NOTE="It comes with nothing learned: it learns from the words you pick and correct, on this Mac only."
fi

cat > "$DIR/INSTALL.txt" <<EOF
Kanmli $VERSION
Type Arabic in Latin letters (Arabizi) and get Arabic script, offline. Moroccan Darija first.

$BASE_NOTE
Nothing you type leaves your Mac.

For macOS 13 or newer, on $MACS.

INSTALL
1. Unzip the file if it is not unzipped yet (double-click it). You get a folder named Kanmli.
2. Open Terminal (Applications > Utilities > Terminal). Type "bash" and a space, drag install.sh from
   the Kanmli folder onto the Terminal window, and press Return.
   This copies Kanmli to ~/Library/Input Methods and registers it. Kanmli is not notarised by Apple,
   so the script also removes the "downloaded from the internet" mark from this app; without that,
   macOS refuses to start it.
3. If Kanmli is not in the input menu (the keyboard icon in the menu bar) yet: open System Settings >
   Keyboard > Text Input > Input Sources > Edit... Click +, choose Arabic, then Kanmli, then Add.
4. Choose Kanmli in the input menu. If typing does nothing, log out and back in once.

TYPING
Type a word in Latin letters (salam, kifach, 9alb) and press Space for the first suggestion.
Up and Down arrows or Option+1 to 9 choose another. Enter inserts it without a space. Esc keeps the
Latin. While Kanmli is selected, its menu in the input menu chooses the dialect: Darija (the default),
Standard Arabic, Egyptian, Levantine, Gulf, Iraqi or Automatic. Control+Shift+D switches between the
last two you used. Only Darija and Standard Arabic are tuned by Kanmli.

UNINSTALL
Delete ~/Library/Input Methods/Kanmli.app and remove Kanmli from the Input Sources list.
What Kanmli learned from you is in ~/Library/Application Support/Kanmli.

LICENCES
See the Licenses folder. The software is Apache-2.0. The language model inside the app is from
Type3arabi, CC BY-NC-SA 4.0: personal, non-commercial use only.
EOF

mkdir -p "$OUT"
if [ -n "$PROFILE" ]; then
  STEM="$(basename "$PROFILE" | sed 's/\.[^.]*$//' | tr -c 'A-Za-z0-9._-' '-' | sed 's/^-*//; s/-*$//')"
  [ -n "$STEM" ] || STEM="profile"
  ZIP="$OUT/Kanmli-$VERSION-$STEM.zip"
else
  ZIP="$OUT/Kanmli-$VERSION.zip"
fi
rm -f "$ZIP"
ditto -c -k --keepParent --noextattr --norsrc "$DIR" "$ZIP"
echo "== packaged ($ARCHS)"
echo "$ZIP"
