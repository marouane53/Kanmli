#!/bin/bash
# Check the Rust core on Linux: get the model, build, run the Rust tests, then the C link test.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BUILD="$ROOT/build"
export CARGO_TARGET_DIR="$BUILD/rust"

echo "== model"
"$ROOT/scripts/fetch-model.sh"

echo "== build"
# Run cargo in core/ so that rustup reads core/rust-toolchain.toml.
(cd "$ROOT/core" && cargo build --release --locked)

echo "== Rust tests"
(cd "$ROOT/core" && cargo test --release --locked)

echo "== C link test"
mkdir -p "$BUILD/tests"
# The system libraries come from: cargo rustc --release --lib -- --print native-static-libs
cc -std=c11 -Wall -Wextra -Werror -I "$ROOT/core/include" "$ROOT/linux/tests/core_smoke.c" \
  "$CARGO_TARGET_DIR/release/libkanmli_core.a" -lgcc_s -lutil -lrt -lpthread -lm -ldl \
  -o "$BUILD/tests/core_smoke"
"$BUILD/tests/core_smoke" "$ROOT/models/type3arabi.dat" "$ROOT/data/default-words.tsv"
echo "== core verified on Linux"
