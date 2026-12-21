#!/bin/bash
# Check the Rust core on Linux: get the model, build, run the Rust tests, then the C link test.
set -euo pipefail
ROOT="$(cd "$(dirname "$(readlink -f "$0")")/../.." && pwd)"
BUILD="$ROOT/build"
export CARGO_TARGET_DIR="$BUILD/rust"
mkdir -p "$BUILD/tests"

echo "== model"
"$ROOT/scripts/fetch-model.sh"

# Run cargo in core/ so that rustup reads core/rust-toolchain.toml.
cd "$ROOT/core"

echo "== build"
# The host triple is explicit, so a build.target in a Cargo config cannot move the archive.
HOST="$(rustc -vV | sed -n 's/^host: //p')"
LIB="$CARGO_TARGET_DIR/$HOST/release/libkanmli_core.a"
# This builds the archive and asks rustc for the system libraries that it needs.
cargo rustc --release --locked --color never --target "$HOST" --lib -- --print native-static-libs \
  >"$BUILD/tests/cargo-rustc.log" 2>&1 || { cat "$BUILD/tests/cargo-rustc.log"; exit 1; }
NATIVE="$(sed -n 's/.*native-static-libs: //p' "$BUILD/tests/cargo-rustc.log")"
[ -n "$NATIVE" ] && [ -f "$LIB" ] || { cat "$BUILD/tests/cargo-rustc.log"; echo "FAIL: no archive or no native library list"; exit 1; }
cargo build --release --locked --target "$HOST" --bins
"$CARGO_TARGET_DIR/$HOST/release/kanmli-profile" check-words "$ROOT/data/default-words.tsv"

echo "== Rust tests"
cargo test --release --locked --target "$HOST" 2>&1 | tee "$BUILD/tests/cargo-test.log"
# cargo test exits 0 even when it runs no tests: require at least one pass.
grep -Eq 'test result: ok\. [1-9][0-9]* passed' "$BUILD/tests/cargo-test.log" \
  || { echo "FAIL: no Rust test ran"; exit 1; }

echo "== C link test"
read -r -a CC_CMD <<<"${CC:-cc}"
# NATIVE is a word list on purpose.
# shellcheck disable=SC2086
"${CC_CMD[@]}" -std=c11 -Wall -Wextra -Werror -I "$ROOT/core/include" "$ROOT/linux/tests/core_smoke.c" \
  "$LIB" $NATIVE -o "$BUILD/tests/core_smoke"
"$BUILD/tests/core_smoke" "$ROOT/models/type3arabi.dat" "$ROOT/data/default-words.tsv"
echo "== core verified on Linux"
