#!/bin/sh
# engine-key.sh -- print the identity of the built engine: its sources and the
# system libraries it links. build-engine.sh stamps the installed binary with
# it so an unchanged engine is not rebuilt, and CI keys its engine cache on it.
# --libs prints the library list the identity covers.
#  - sources: every file under src-tauri/engine (sources, Cargo.lock, the
#    nightly pin; the engine is its own workspace with no path dependencies,
#    build output excluded) plus scripts/build-engine.sh and engine-env.sh,
#    which set the build's flags and pin the libraries it builds itself.
#  - libraries: on the vcpkg backend (Windows), vcpkg's record of its installed
#    ports and their versions. Elsewhere, each pkg-config module the engine's
#    crates probe, and every module those require, named by the package that
#    installed its .pc file (dpkg), else by its resolved path and checksum
#    (Homebrew's Cellar path carries the version).
# POSIX sh.
set -eu
unset CDPATH
ROOT=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
cd "$ROOT"
# shellcheck source=scripts/engine-env.sh
. "$ROOT/scripts/engine-env.sh"

# The modules tectonic's library bridges, libxml and libxslt probe.
MODULES="icu-uc freetype2 graphite2 libpng fontconfig libxml-2.0 libxslt libexslt"

# provider PC: the package that installed a .pc file, with its version.
provider() {
    pkg=""
    if command -v dpkg-query >/dev/null 2>&1; then
        pkg=$(dpkg-query -S "$1" 2>/dev/null | head -n 1) || pkg=""
    fi
    if [ -n "$pkg" ]; then
        pkg=${pkg%%: *}
        printf '%s %s\n' "$pkg" "$(dpkg-query -W -f='${Version}' "$pkg")"
    else
        printf '%s %s\n' "$(realpath "$1")" "$(cksum <"$1" | cut -d' ' -f1)"
    fi
}

libs() {
    if [ "${TECTONIC_DEP_BACKEND:-}" = vcpkg ]; then
        root=${VCPKG_ROOT:-}
        if [ -n "$root" ] && command -v cygpath >/dev/null 2>&1; then root=$(cygpath -u "$root"); fi
        status="$root/installed/vcpkg/status"
        if [ -f "$status" ]; then tr -d '\r' <"$status"; else echo "vcpkg: no $status"; fi
        return
    fi
    command -v pkg-config >/dev/null 2>&1 || { echo "pkg-config: missing"; return; }
    todo=$MODULES
    seen=" "
    while [ -n "$todo" ]; do
        # shellcheck disable=SC2086 # split the work list into words
        set -- $todo
        [ $# -gt 0 ] || break
        m=$1
        shift
        todo=$*
        case "$seen" in (*" $m "*) continue ;; esac
        seen="$seen$m "
        if pkg-config --exists "$m"; then
            echo "$m: $(provider "$(pkg-config --variable=pcfiledir "$m")/$m.pc")"
            todo="$todo $(pkg-config --print-requires --print-requires-private "$m" | awk '{ print $1 }' | xargs)"
        else
            echo "$m: absent"
        fi
    done | LC_ALL=C sort
}

if [ "${1:-}" = --libs ]; then
    libs
    exit 0
fi
sum=$({
    find src-tauri/engine -name target -prune -o -type f -print | LC_ALL=C sort | while IFS= read -r f; do
        printf '%s\n' "$f"
        tr -d '\r' <"$f"
    done
    for f in scripts/build-engine.sh scripts/engine-env.sh; do
        printf '%s\n' "$f"
        tr -d '\r' <"$f"
    done
    libs
} | cksum | cut -d' ' -f1)
printf 'engine-%s\n' "$sum"
