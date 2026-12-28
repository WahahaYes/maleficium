#!/bin/sh
# Print the folder of TeX files the scripts use: MFW_TEX, else the one the app
# installs and shares with every checkout,
# <local app data>/maleficium-tex/<first 16 digits of the pinned sha256>.
# It only names the folder: `maleficium-engine tex` installs it.
# POSIX sh.
set -eu
unset CDPATH
ROOT=$(cd -- "$(dirname -- "$0")/.." && pwd -P)

if [ -n "${MFW_TEX:-}" ]; then
    printf '%s\n' "$MFW_TEX"
    exit
fi
case "$(uname -s)" in
    (Darwin) data="$HOME/Library/Application Support" ;;
    # C:/ form, which a native Windows binary and the shell both read.
    (MINGW* | MSYS*) data=$(cygpath -m "$LOCALAPPDATA") ;;
    (*) data=${XDG_DATA_HOME:-$HOME/.local/share} ;;
esac
sha256=$(sh "$ROOT/scripts/pins.sh" tex.sha256)
printf '%s/maleficium-tex/%.16s\n' "$data" "$sha256"
