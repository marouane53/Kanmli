#!/bin/bash
# All automated tests, off screen: the Rust bridge (cargo test), the input method's typing logic
# (app/Tests: the real Composer, key translation and engine, driven by synthetic keys into a mock app),
# the two kinds of packaged copy (scripts/package.sh) started with an empty user folder, and a copy of
# this Mac's learned words loaded by this build (counts only).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BUILD="$ROOT/build"
MODEL="$ROOT/models/type3arabi.dat"
TOOL="$BUILD/rust/release/kanmli-profile"

echo "== build"
"$ROOT/scripts/build.sh" | grep -E "rows|built"
"$TOOL" check-words "$ROOT/data/default-words.tsv" --against "$ROOT"/eval/lists/*.tsv | tail -n +2

echo "== Rust bridge tests"
(cd "$ROOT/core" && CARGO_TARGET_DIR="$BUILD/rust" cargo test --release --locked -q 2>&1 | grep -E "test result: ok. [1-9]|FAILED|panicked" )

echo "== input method tests"
mkdir -p "$BUILD/tests"
xcrun swiftc -O -swift-version 5 -I "$ROOT/core/include" -L "$BUILD/lib" -framework Cocoa -framework Carbon \
  "$ROOT/app/Sources/Engine.swift" "$ROOT/app/Sources/Settings.swift" "$ROOT/app/Sources/KeyLayout.swift" \
  "$ROOT/app/Sources/Composer.swift" "$ROOT/app/Sources/Migration.swift" "$ROOT/app/Tests/main.swift" \
  -o "$BUILD/tests/KanmliTests"
KANMLI_ROOT="$ROOT" "$BUILD/tests/KanmliTests"

# Unzip a package and check what is inside.
unpack() {   # zip, folder
  ditto -x -k "$1" "$2"
  local D="$2/Kanmli"
  for f in Kanmli.app/Contents/Resources/type3arabi.dat Kanmli.app/Contents/Resources/default-words.tsv \
           install.sh INSTALL.txt Licenses/NOTICE.txt Licenses/LICENSE-Apache-2.0.txt \
           Licenses/type3arabi-changes-by-kanmli.patch; do
    [ -e "$D/$f" ] || { echo "FAIL: $f is not in $(basename "$1")"; exit 1; }
  done
  codesign --verify "$D/Kanmli.app"
}
expect() {   # what, expected, got
  if [ "$2" = "$3" ]; then echo "ok: $1"; else echo "FAIL: $1:"; echo "$3"; exit 1; fi
}

P=""
C=""
cleanup() { rm -rf ${P:+"$P"} ${C:+"$C"}; }
trap cleanup EXIT

echo "== the public release, started with an empty user folder"
P="$BUILD/test-package"
rm -rf "$P"
mkdir -p -m 700 "$P/home"
if ! "$ROOT/scripts/package.sh" --out "$P/dist" >"$P/package.log" 2>&1; then
  cat "$P/package.log"; echo "FAIL: scripts/package.sh"; exit 1
fi
unpack "$P"/dist/Kanmli-*.zip "$P/public"
D="$P/public/Kanmli"
EXTRA="$(cd "$D/Kanmli.app/Contents/Resources" && ls | grep -vxE 'type3arabi.dat|default-words.tsv|MenuIcon.tiff|Licenses' || true)"
[ -z "$EXTRA" ] || { echo "FAIL: unexpected files in the public release: $EXTRA"; exit 1; }
[ ! -e "$D/Writing profile - listing.txt" ] || { echo "FAIL: a listing in the public release"; exit 1; }
cmp -s "$D/Kanmli.app/Contents/Resources/default-words.tsv" "$ROOT/data/default-words.tsv" \
  || { echo "FAIL: the release's word list is not data/default-words.tsv"; exit 1; }
OUT="$(KANMLI_HOME="$P/home" "$D/Kanmli.app/Contents/MacOS/Kanmli" --top salam | head -1)"
expect "the public release has no base ($(lipo -archs "$D/Kanmli.app/Contents/MacOS/Kanmli"))" "$(printf 'base\tnone\t0')" "$OUT"

echo "== a copy with a writing profile as its base, started with an empty user folder"
rm -rf "$P/home" "$P/dist"
mkdir -p -m 700 "$P/home"
printf 'Kanmli writing profile\t1\nname\tTest\n9dim\tقديم\tchosen\t1\nblablaz\tبلابلاز\tchosen\t1\n' > "$P/test.kanmli"
if ! "$ROOT/scripts/package.sh" "$P/test.kanmli" --out "$P/dist" >"$P/package.log" 2>&1; then
  cat "$P/package.log"; echo "FAIL: scripts/package.sh PROFILE"; exit 1
fi
unpack "$P"/dist/Kanmli-*-test.zip "$P/profile"
D="$P/profile/Kanmli"
[ -e "$D/Kanmli.app/Contents/Resources/base.kanmli" ] && [ -e "$D/Writing profile - listing.txt" ] \
  || { echo "FAIL: the profile or its listing is not in the package"; exit 1; }
OUT="$(KANMLI_HOME="$P/home" "$D/Kanmli.app/Contents/MacOS/Kanmli" --top 9dim blablaz | grep -v '^default words')"
expect "the base's words come first in a fresh install" "$(printf 'base\tbundled\t2\n9dim\tقديم\nblablaz\tبلابلاز')" "$OUT"
OUT="$(KANMLI_HOME="$P/home" "$D/Kanmli.app/Contents/MacOS/Kanmli" --top --dialect standard blablaz | tail -1)"
expect "and in standard Arabic" "$(printf 'blablaz\tبلابلاز')" "$OUT"
rm -rf "$P"
P=""

echo "== this Mac's learned words, loaded by this build (counts only)"
if [ "${KANMLI_CHECK_USER_DATA:-0}" = "1" ]; then
  C="$(mktemp -d "$BUILD/test-journal.XXXXXX")"
  chmod 700 "$C"
  OWN="$HOME/Library/Application Support/Kanmli/user"
  if [ -f "$OWN/journal.t3j" ] || [ -f "$OWN/snapshot.t3u" ]; then
    echo "-- Kanmli's own folder"
    cp -R "$OWN" "$C/own"
    "$TOOL" journal-check "$C/own" --model "$MODEL"
  fi
  # The folder of a build from before 0.4, copied the way a first start copies it.
  while IFS= read -r line; do
    echo "${line//"$C/"/}"
  done < <(KANMLI_HOME="$C/migrated" "$BUILD/Kanmli.app/Contents/MacOS/Kanmli" --migrate)
  if [ -d "$C/migrated/user" ]; then
    echo "-- the earlier build's folder, as Kanmli copies it"
    "$TOOL" journal-check "$C/migrated/user" --model "$MODEL"
  fi
  [ -d "$C/own" ] || [ -d "$C/migrated/user" ] || echo "skipped: no learned words on this Mac"
else
  echo "skipped: set KANMLI_CHECK_USER_DATA=1 to check a copy of this Mac's learned words"
fi
