#!/bin/sh
# pins.sh <key> -- print one pinned input: tex.url or tex.sha256 from
# pins.toml, or tectonic, the Tectonic version src-tauri/engine/Cargo.toml
# pins. Exits 1 when the pin is missing, 2 on an unknown key.
# POSIX sh.
set -eu
unset CDPATH
ROOT=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
case "${1:-}" in
    tex.url | tex.sha256) file=$ROOT/pins.toml section=tex key=${1#tex.} ;;
    tectonic) file=$ROOT/src-tauri/engine/Cargo.toml section=dependencies key=tectonic ;;
    *) echo "usage: pins.sh tex.url|tex.sha256|tectonic" >&2; exit 2 ;;
esac
val=$(awk -v s="[$section]" -v k="$key" '
    /^\[/ { on = ($0 == s); next }
    on && $1 == k && $2 == "=" {
        v = $3; gsub(/^"=?|"$/, "", v); print v; exit
    }' "$file")
[ -n "$val" ] || { echo "pins: $1 not found in $file" >&2; exit 1; }
printf '%s\n' "$val"
