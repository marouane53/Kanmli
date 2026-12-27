#!/usr/bin/env bash
# kanmli-ctl on an empty, scratch user folder: the commands run and say what they do.
set -euo pipefail
ctl=$1
export KANMLI_HOME=$(mktemp -d)
trap 'rm -rf "$KANMLI_HOME"' EXIT

fail() { echo "FAIL ctl_test: $*" >&2; exit 1; }

"$ctl" score | grep -q "no words yet" || fail "score on a new folder"
[ -z "$("$ctl" recent)" ] || fail "recent on a new folder is empty"
"$ctl" export "$KANMLI_HOME/out.t3learn" | grep -q "Written" || fail "export"
[ -s "$KANMLI_HOME/out.t3learn" ] || fail "export wrote a file"
"$ctl" import "$KANMLI_HOME/out.t3learn" --force | grep -q "Added" || fail "import"
"$ctl" forget 9dim --force | grep -q "Forgotten" || fail "forget"
"$ctl" forget-all --force | grep -q "forgotten" || fail "forget-all"
"$ctl" import /nonexistent --force 2>/dev/null && fail "import of a missing file must fail"
set +e
"$ctl" forget "" --force 2>/dev/null; [ $? -eq 2 ] || fail "forget with an empty word: exit 2"
"$ctl" forget-all extra 2>/dev/null; [ $? -eq 2 ] || fail "forget-all with an argument: exit 2"
"$ctl" recent foo 2>/dev/null; [ $? -eq 2 ] || fail "recent with a bad number: exit 2"
"$ctl" score 0 2>/dev/null; [ $? -eq 2 ] || fail "score 0: exit 2"
"$ctl" score 7 extra 2>/dev/null; [ $? -eq 2 ] || fail "score with extra arguments: exit 2"
"$ctl" 2>/dev/null; [ $? -eq 2 ] || fail "no command: usage, exit 2"
"$ctl" nonsense 2>/dev/null; [ $? -eq 2 ] || fail "unknown command: usage, exit 2"
set -e
echo "ctl_test: ok"
