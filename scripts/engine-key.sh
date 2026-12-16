#!/bin/sh
# engine-key.sh -- print the identity of the built engine, one key for all four
# triples: engine-<sha256[:16]> over the tracked files that pin it, as sorted
# (path, bytes with CR stripped) pairs, plus the CI runner each OS builds on.
# build-engine.sh stamps the installed binary with it so an unchanged engine is
# not rebuilt, and the engine release and fetch-engine.sh name assets by it.
#  - files: everything git tracks under src-tauri/engine (sources, Cargo.lock,
#    the nightly pin, vcpkg.json), scripts/build-engine.sh and engine-env.sh,
#    which set the build's flags and pin the libraries it builds itself, and
#    the Linux and macOS package lists.
#  - runners: the images and the Windows triplet, as literal lines.
# Untracked files (target/, vcpkg_installed/, notes) never change it. Fails
# outside a git checkout.
# POSIX sh.
set -eu
unset CDPATH
ROOT=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
cd "$ROOT"

git rev-parse --is-inside-work-tree >/dev/null 2>&1 || {
    echo "engine-key: $ROOT is not a git checkout" >&2
    exit 1
}
files=$(git ls-files -- src-tauri/engine scripts/build-engine.sh scripts/engine-env.sh \
    scripts/linux-engine-deps.txt scripts/macos-brew.txt | LC_ALL=C sort)
[ -n "$files" ] || { echo "engine-key: git tracks no engine files" >&2; exit 1; }

sum=$({
    printf '%s\n' "$files" | while IFS= read -r f; do
        printf '%s\n' "$f"
        tr -d '\r' <"$f"
    done
    echo "linux=ubuntu-24.04"
    echo "windows=windows-2025,x64-windows-static"
    echo "macos=macos-15,macos-15-intel"
} | if command -v sha256sum >/dev/null 2>&1; then sha256sum; else shasum -a 256; fi | cut -c1-16)
printf 'engine-%s\n' "$sum"
