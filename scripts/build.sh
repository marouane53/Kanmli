#!/bin/bash
# Build Kanmli.app into build/Kanmli.app from a clean checkout.
# Needs: Rust (rustup; core/rust-toolchain.toml names the version), the Xcode command line tools
# (swiftc), and the language model in models/type3arabi.dat (scripts/fetch-model.sh downloads it).
# Nothing else is downloaded except, on a first build, the engine's Rust crates (bytemuck, memmap2,
# libc) into Cargo's cache if they are not there yet. The app itself has no network code.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BUILD="${KANMLI_BUILD:-$ROOT/build}"   # scripts/package.sh builds into build/package
RUST_TARGET="$ROOT/build/rust"             # shared, so a package build reuses the compiled engine
APP="$BUILD/Kanmli.app"
TOOLCHAIN="${KANMLI_TOOLCHAIN:-}"   # e.g. +1.99.1
CARGO=(cargo)
[ -n "$TOOLCHAIN" ] && CARGO+=("$TOOLCHAIN")
MODEL="$ROOT/models/type3arabi.dat"
MODEL_SHA="ee62d19aba4c64818ff0bbabcc7d2db9a3abcd8bb629da4fba5982de8a47a9bb"

WORDS="$ROOT/data/default-words.tsv"

[ -f "$MODEL" ] || { echo "missing $MODEL: run scripts/fetch-model.sh"; exit 1; }
echo "== checking the model"
echo "$MODEL_SHA  $MODEL" | shasum -a 256 -c - >/dev/null || { echo "models/type3arabi.dat is not the expected file: run scripts/fetch-model.sh"; exit 1; }

echo "== checking the default word list"
(cd "$ROOT/core" && CARGO_TARGET_DIR="$RUST_TARGET" "${CARGO[@]}" build -q --release --locked --bin kanmli-profile)
"$RUST_TARGET/release/kanmli-profile" check-words "$WORDS"

ARCHS="${KANMLI_ARCHS:-$(uname -m)}"   # arm64, or "arm64 x86_64" for a universal app
echo "== building the Rust engine ($ARCHS)"
LIBS=()
for a in $ARCHS; do
  case "$a" in arm64) T=aarch64-apple-darwin ;; x86_64) T=x86_64-apple-darwin ;; *) echo "unknown arch $a"; exit 1 ;; esac
  (cd "$ROOT/core" && CARGO_TARGET_DIR="$RUST_TARGET" MACOSX_DEPLOYMENT_TARGET=13.0 \
     "${CARGO[@]}" build --release --locked --target "$T" --lib)
  LIBS+=("$RUST_TARGET/$T/release/libkanmli_core.a")
done
mkdir -p "$BUILD/lib"
if [ ${#LIBS[@]} -gt 1 ]; then lipo -create "${LIBS[@]}" -output "$BUILD/lib/libkanmli_core.a"
else cp "${LIBS[0]}" "$BUILD/lib/libkanmli_core.a"; fi

echo "== building the Swift input method"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
BINS=()
for a in $ARCHS; do
  xcrun swiftc -O -swift-version 5 -target "$a-apple-macos13.0" \
    -I "$ROOT/core/include" -L "$BUILD/lib" \
    -framework Cocoa -framework InputMethodKit -framework Carbon \
    "$ROOT"/app/Sources/*.swift -o "$BUILD/Kanmli-$a"
  BINS+=("$BUILD/Kanmli-$a")
done
if [ ${#BINS[@]} -gt 1 ]; then lipo -create "${BINS[@]}" -output "$APP/Contents/MacOS/Kanmli"
else cp "${BINS[0]}" "$APP/Contents/MacOS/Kanmli"; fi

cp "$ROOT/app/Info.plist" "$APP/Contents/Info.plist"
cp "$ROOT/app/Resources/MenuIcon.tiff" "$APP/Contents/Resources/"
cp "$MODEL" "$APP/Contents/Resources/type3arabi.dat"
cp "$WORDS" "$APP/Contents/Resources/default-words.tsv"
mkdir -p "$APP/Contents/Resources/Licenses"
cp "$ROOT/LICENSE" "$APP/Contents/Resources/Licenses/LICENSE"
cp "$ROOT/NOTICE" "$APP/Contents/Resources/Licenses/NOTICE"
for f in LICENSE NOTICE.md COPYRIGHT.md DATASETS.md; do
  cp "$ROOT/vendor/type3arabi-1.1.5/$f" "$APP/Contents/Resources/Licenses/type3arabi-$f"
done

echo "== signing (ad hoc: this Mac only)"
codesign --force --sign - --timestamp=none "$APP"
codesign --verify "$APP"
echo "built $APP"
