#!/bin/bash
# Compare the same settings as the shipping keyboard, including the default word list.
set -euo pipefail
cd "$(dirname "$0")/.."
baseline=eval/baseline
(cd core && CARGO_TARGET_DIR=../build/rust cargo build --quiet --release --locked --bin kanmli-eval)
for pair in darija-182:darija darija-dev-60:darija standard-arabic-59:standard; do
  list=${pair%%:*}
  dialect=${pair##*:}
  build/rust/release/kanmli-eval "eval/lists/$list.tsv" --first --dialect "$dialect" \
    --model models/type3arabi.dat --words data/default-words.tsv \
    | diff -u "$baseline/$list.$dialect.tsv" -
done
scripts/eval.sh | diff -u "$baseline/public.txt" -
scripts/eval.sh --dialects | diff -u "$baseline/dialects.txt" -
echo "First choices and top-three accuracy match the reviewed baseline."
