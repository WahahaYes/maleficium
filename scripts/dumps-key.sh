#!/bin/sh
# dumps-key.sh -- print the identity of the latexml format dumps,
# dumps-<latexml version>-<sha256(bundle url)[:12]>: the latexml version
# pinned by src-tauri/engine/Cargo.lock and the bundle URL pinned in
# pins.toml. A dump is valid for exactly one such pair, so build-engine.sh
# stamps the dumps with it and the engine release names its dumps by it.
# POSIX sh.
set -eu
unset CDPATH
ROOT=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
url=$(sh "$ROOT/scripts/pins.sh" bundle.url)
ver=$(awk '$0 == "name = \"latexml\"" { getline; gsub(/[^0-9.]/, "", $3); print $3; exit }' "$ROOT/src-tauri/engine/Cargo.lock")
[ -n "$ver" ] || { echo "dumps-key: latexml not found in src-tauri/engine/Cargo.lock" >&2; exit 1; }
sum=$(printf '%s' "$url" | if command -v sha256sum >/dev/null 2>&1; then sha256sum; else shasum -a 256; fi | cut -c1-12)
printf 'dumps-%s-%s\n' "$ver" "$sum"
