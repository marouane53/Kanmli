#!/bin/bash
# Measure Kanmli's word choices, offline, with the same engine, dialects and default word list as the
# input method. Nothing is learned.
#
#   scripts/eval.sh                       the two tuned lists in eval/lists/, Darija and standard Arabic
#   scripts/eval.sh --dialects            upstream's test rows for each dialect (vendor/.../data/eval)
#   scripts/eval.sh my-words.tsv          your own list, Darija and standard Arabic, with the misses
#   scripts/eval.sh my-words.tsv --dialect egyptian --k 5
#
# A list is a text file with one word per line: the Latin you type, a TAB, then the Arabic you expect
# (several spellings separated by |). Example line:   lkhedma<TAB>الخدمة
# Lines starting with # are ignored. Diacritics are ignored when comparing.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
EVAL="$ROOT/build/rust/release/kanmli-eval"
WORDS="$ROOT/data/default-words.tsv"
TOOLCHAIN="${KANMLI_TOOLCHAIN:-}"
CARGO=(cargo)
[ -n "$TOOLCHAIN" ] && CARGO+=("$TOOLCHAIN")
(cd "$ROOT/core" && CARGO_TARGET_DIR="$ROOT/build/rust" "${CARGO[@]}" build -q --release --locked --bin kanmli-eval)
run() { "$EVAL" "$@" --words "$WORDS" --model "$ROOT/models/type3arabi.dat"; }
row() {   # list, dialect, label, extra args
  local line; line=$(run "$1" --dialect "$2" "${@:4}" | tail -1)
  echo "| $3 | $2 |$(echo "$line" | cut -d'|' -f3)|$(echo "$line" | cut -d'|' -f4)|$(echo "$line" | cut -d'|' -f5)|"
}
if [ $# -gt 0 ] && [ "$1" != "--dialects" ] && [[ "$1" != -* ]]; then
  [ -f "$1" ] || { echo "no such list file: $1" >&2; exit 1; }
  FILE="$1"; shift
  if [[ " $* " == *" --dialect "* ]]; then run "$FILE" --misses "$@"; exit; fi
  for d in darija standard; do run "$FILE" --dialect "$d" --misses "$@"; echo; done
  exit
fi
K_LABEL="3"
prev=""
for arg in "$@"; do
  if [ "$prev" = "--k" ]; then K_LABEL="$arg"; fi
  prev="$arg"
done
echo "| list | dialect | n | first choice | in first $K_LABEL |"
echo "|---|---|---|---|---|"
if [ "${1:-}" = "--dialects" ]; then
  shift
  UP="$ROOT/vendor/type3arabi-1.1.5/data/eval"
  mkdir -p "$ROOT/build"
  UP_TMP="$(mktemp "$ROOT/build/upstream-eval.XXXXXX.tsv")"
  trap 'rm -f "$UP_TMP"' EXIT
  cat "$UP/smoke.tsv" "$UP/everyday.tsv" > "$UP_TMP"
  for pair in EGY:egyptian LEV:levantine GLF:gulf IRQ:iraqi MAG:darija MSA:standard; do
    code="${pair%%:*}"; d="${pair##*:}"
    row "$UP_TMP" "$d" "upstream $code rows" --rows "$code" "$@"
  done
  for d in darija standard egyptian levantine gulf iraqi auto; do
    row "$UP_TMP" "$d" "upstream rows for every dialect (*)" --rows "*" "$@"
  done
  exit
fi
for list in darija-182 standard-arabic-59 darija-dev-60; do
  for d in darija standard; do
    row "$ROOT/eval/lists/$list.tsv" "$d" "$list" "$@"
  done
done
