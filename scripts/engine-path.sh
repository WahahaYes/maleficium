#!/bin/sh
# Print the absolute path of this host's engine,
# src-tauri/binaries/maleficium-engine-<host triple>[.exe], where
# scripts/build-engine.sh installs it. Binaries other than the Tauri app find
# the engine through MFW_ENGINE, so harnesses set
#   MFW_ENGINE="${MFW_ENGINE:-$(sh scripts/engine-path.sh)}"
# It only names the path: the file may not exist yet.
# POSIX sh.
set -eu
unset CDPATH
ROOT=$(cd -- "$(dirname -- "$0")/.." && pwd -P)

case "$(uname -s) $(uname -m)" in
    ("Linux x86_64") TRIPLE=x86_64-unknown-linux-gnu; EXE="" ;;
    ("Darwin arm64") TRIPLE=aarch64-apple-darwin; EXE="" ;;
    ("Darwin x86_64") TRIPLE=x86_64-apple-darwin; EXE="" ;;
    (MINGW64*" x86_64") TRIPLE=x86_64-pc-windows-msvc; EXE=".exe" ;;
    (*) echo "engine-path: no engine build for $(uname -s) $(uname -m)" >&2; exit 1 ;;
esac
echo "$ROOT/src-tauri/binaries/maleficium-engine-$TRIPLE$EXE"
