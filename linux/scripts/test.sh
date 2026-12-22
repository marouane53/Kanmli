#!/bin/bash
# Run all Linux checks: the Rust core, then the typing rules and the Fcitx5 addon.
#
#   linux/scripts/test.sh          everything
#   linux/scripts/test.sh --quick  skip the Rust core checks
# Needs: fcitx5, cmake, a C++ compiler, Rust (rustup), curl.
set -euo pipefail
ROOT="$(cd "$(dirname "$(readlink -f "$0")")/../.." && pwd)"
BUILD="$ROOT/build/linux"
QUICK=0
for arg in "$@"; do
  case "$arg" in
    --quick) QUICK=1 ;;
    *) echo "unknown option: $arg"; exit 2 ;;
  esac
done

if [ "$QUICK" = 0 ]; then
  echo "== core"
  "$ROOT/linux/scripts/verify-core.sh"
else
  "$ROOT/scripts/fetch-model.sh"
fi

echo "== build"
cmake -S "$ROOT/linux" -B "$BUILD" -DCMAKE_BUILD_TYPE=Release -DKANMLI_TESTS=ON
cmake --build "$BUILD"

echo "== tests"
# composer_test: the typing rules with a mock text field. addon_test: the addon in a real Fcitx5 instance.
ctest --test-dir "$BUILD" --output-on-failure
