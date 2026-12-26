#!/bin/bash
# Download the language model (type3arabi.dat, 62 MB) into models/ and check its SHA-256.
# For building Kanmli from source; the app itself has no network code.
#
#   scripts/fetch-model.sh                  from the Kanmli release that hosts the model
#   KANMLI_MODEL_URL=URL scripts/fetch-model.sh     from another copy (also file:///path)
#
# The model is the Type3arabi language model (data version 2026120301), Copyright 2026 Hassan Obaida,
# licensed under CC BY-NC-SA 4.0: non-commercial use only. See NOTICE.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
URL="${KANMLI_MODEL_URL:-https://github.com/marouane53/Kanmli/releases/download/model-2026120301/type3arabi.dat}"
SHA="ee62d19aba4c64818ff0bbabcc7d2db9a3abcd8bb629da4fba5982de8a47a9bb"
OUT="$ROOT/models/type3arabi.dat"

sha256() {
  if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | cut -d' ' -f1
  else sha256sum "$1" | cut -d' ' -f1; fi
}

mkdir -p "$ROOT/models"
if [ -f "$OUT" ] && [ "$(sha256 "$OUT")" = "$SHA" ]; then
  echo "models/type3arabi.dat is already here and correct"
  exit 0
fi
TMP="$(mktemp "$ROOT/models/type3arabi.dat.download.XXXXXX")"
trap 'rm -f "$TMP"' EXIT
echo "downloading $URL"
curl --fail --location --proto '=https,file' --proto-redir '=https' --connect-timeout 15 --retry 3 --output "$TMP" "$URL"
GOT="$(sha256 "$TMP")"
if [ "$GOT" != "$SHA" ]; then
  echo "the downloaded file is not the expected model (SHA-256 $GOT, expected $SHA)"
  exit 1
fi
mv "$TMP" "$OUT"
trap - EXIT
echo "models/type3arabi.dat: SHA-256 checked"
