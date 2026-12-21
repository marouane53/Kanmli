#!/bin/bash
# Check the Rust core on Linux: get the model, build, run the Rust tests, then the C link test.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BUILD="$ROOT/build"
export CARGO_TARGET_DIR="$BUILD/rust"
unset CARGO_BUILD_TARGET   # the archive must be in $CARGO_TARGET_DIR/release

echo "== model"
"$ROOT/scripts/fetch-model.sh"

echo "== build"
# Run cargo in core/ so that rustup reads core/rust-toolchain.toml.
(cd "$ROOT/core" && cargo build --release --locked)

echo "== Rust tests"
mkdir -p "$BUILD/tests"
(cd "$ROOT/core" && cargo test --release --locked) 2>&1 | tee "$BUILD/tests/cargo-test.log"
# cargo test exits 0 even when it runs no tests: require at least one pass.
grep -Eq 'test result: ok\. [1-9][0-9]* passed' "$BUILD/tests/cargo-test.log" \
  || { echo "FAIL: no Rust test ran"; exit 1; }

echo "== C link test"
# The system libraries that the Rust archive needs, as reported by rustc.
NATIVE="$(cd "$ROOT/core" && cargo rustc --release --locked --lib -- --print native-static-libs 2>&1 \
  | sed -n 's/^note: native-static-libs: //p')"
[ -n "$NATIVE" ] || { echo "FAIL: rustc gave no native library list"; exit 1; }
# NATIVE is a word list on purpose.
# shellcheck disable=SC2086
"${CC:-cc}" -std=c11 -Wall -Wextra -Werror -I "$ROOT/core/include" "$ROOT/linux/tests/core_smoke.c" \
  "$CARGO_TARGET_DIR/release/libkanmli_core.a" $NATIVE -o "$BUILD/tests/core_smoke"
"$BUILD/tests/core_smoke" "$ROOT/models/type3arabi.dat" "$ROOT/data/default-words.tsv"
echo "== core verified on Linux"
