#!/bin/sh
# fetch-engine.sh -- put this host's engine and the latexml format dumps in
# place without building them: the engine at the path scripts/engine-path.sh
# names, the dumps in src-tauri/resources/dumps/ with a .stamp of their key.
# Both come from a cache shared by every checkout and lane,
#   ${XDG_CACHE_HOME:-$HOME/.cache}/maleficium/engines/<key>/
# (one per engine key and one per dumps key; a hit makes no network call).
# A miss fills it from, in order:
#  1. ENGINE_RUN_ARTIFACT_DIR, CI's download of this run's engine.yml
#     artifacts <key>-<triple> and <dumps key>;
#  2. the engine release (no auth): maleficium-<key>-<triple>[.exe],
#     checked against SHA256SUMS-<key>, and <dumps key>.tar.gz against its
#     .sha256;
#  3. with gh signed in, those run artifacts from the newest CI run of the
#     current branch that has them.
# Else it exits 3. The binary is copied, not linked, and touched only when it
# changes: tauri-build reruns on mtimes, and Windows links need developer mode.
# POSIX sh.
set -eu
unset CDPATH
ROOT=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
REPO=WahahaYes/maleficium
RELEASE=https://github.com/$REPO/releases/download/engine

die() { echo "fetch-engine: $1" >&2; exit 1; }
say() { echo "fetch-engine: $1"; }
sha256() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

key=$(sh "$ROOT/scripts/engine-key.sh") || die "cannot read the engine key"
dumps_key=$(sh "$ROOT/scripts/dumps-key.sh") || die "cannot read the dumps key"
engine=$(sh "$ROOT/scripts/engine-path.sh") || exit 1
name=${engine##*/maleficium-engine-}
triple=${name%.exe}
exe=${name#"$triple"}
asset=maleficium-$key-$triple$exe
dumps_asset=$dumps_key.tar.gz
CACHE=${XDG_CACHE_HOME:-$HOME/.cache}/maleficium/engines

tmp=$(mktemp -d "${TMPDIR:-/tmp}/maleficium-fetch-XXXXXX")
trap 'rm -rf "$tmp"' EXIT

# store <key> <file>: move a verified file into the key's cache dir.
store() {
    mkdir -p "$CACHE/$1"
    mv -f "$2" "$CACHE/$1/.${2##*/}.part"
    mv -f "$CACHE/$1/.${2##*/}.part" "$CACHE/$1/${2##*/}"
}
# check <file> <sums file>: the file's sha256 is the one its sums line gives.
check() {
    want=$(awk -v f="${1##*/}" '$2 == f || $2 == "*" f { print $1 }' "$2")
    [ -n "$want" ] || die "no checksum for ${1##*/} in ${2##*/}"
    [ "$(sha256 "$1")" = "$want" ] || die "checksum mismatch for ${1##*/}"
}
# get <asset>: download a release asset into $tmp; fails when it is missing.
get() { curl -fsSL -o "$tmp/$1" "$RELEASE/$1" 2>/dev/null; }
# from_run <artifact>: download a run artifact of the current branch into $tmp.
from_run() {
    gh auth status >/dev/null 2>&1 || return 1
    branch=$(git -C "$ROOT" rev-parse --abbrev-ref HEAD) || return 1
    run=$(gh api "repos/$REPO/actions/artifacts?name=$1" --jq \
        "[.artifacts[] | select(.expired | not) | select(.workflow_run.head_branch == \"$branch\")][0].workflow_run.id // empty" \
        2>/dev/null) || return 1
    [ -n "$run" ] || return 1
    say "$1 from CI run $run ($branch)"
    gh run download "$run" -R "$REPO" -n "$1" -D "$tmp" >/dev/null
}
missing() {
    echo "fetch-engine: no published $1: run make build-engine (36-65 min, a few GB of RAM)$2" >&2
    exit 3
}

if [ ! -f "$CACHE/$key/$asset" ]; then
    art=${ENGINE_RUN_ARTIFACT_DIR:-}
    if [ -n "$art" ] && [ -f "$art/$asset" ]; then
        say "$asset from $art"
        cp "$art/$asset" "$tmp/$asset"
    elif get "$asset" && get "SHA256SUMS-$key"; then
        say "$asset from the engine release"
        check "$tmp/$asset" "$tmp/SHA256SUMS-$key"
    elif ! from_run "$key-$triple"; then
        missing "engine for $key" " or set MFW_ENGINE"
    fi
    store "$key" "$tmp/$asset"
fi

if [ ! -f "$CACHE/$dumps_key/$dumps_asset" ]; then
    art=${ENGINE_RUN_ARTIFACT_DIR:-}
    if [ -n "$art" ] && [ -f "$art/$dumps_asset" ]; then
        say "$dumps_asset from $art"
        cp "$art/$dumps_asset" "$art/$dumps_asset.sha256" "$tmp/"
    elif get "$dumps_asset" && get "$dumps_asset.sha256"; then
        say "$dumps_asset from the engine release"
    elif ! from_run "$dumps_key"; then
        missing "dumps for $dumps_key" ""
    fi
    check "$tmp/$dumps_asset" "$tmp/$dumps_asset.sha256"
    store "$dumps_key" "$tmp/$dumps_asset"
fi

mkdir -p "$(dirname -- "$engine")"
if ! cmp -s "$CACHE/$key/$asset" "$engine"; then
    cp "$CACHE/$key/$asset" "$engine.part"
    chmod 755 "$engine.part"
    mv -f "$engine.part" "$engine"
    touch "$engine"
    say "installed $key at $engine"
fi
# build-engine.sh skips its build when the stamp matches the key.
printf '%s\n' "$key" >"$(dirname -- "$engine")/.engine-stamp"

DUMPS=$ROOT/src-tauri/resources/dumps
if [ "$(cat "$DUMPS/.stamp" 2>/dev/null)" != "$dumps_key" ] || ! ls "$DUMPS"/latex.*.dump.txt >/dev/null 2>&1; then
    mkdir -p "$DUMPS"
    rm -f "$DUMPS"/*.dump.txt "$DUMPS"/*.version "$DUMPS/.stamp"
    tar -xzmf "$CACHE/$dumps_key/$dumps_asset" -C "$DUMPS" || die "cannot unpack $dumps_asset"
    printf '%s\n' "$dumps_key" >"$DUMPS/.stamp"
    say "unpacked $dumps_key into $DUMPS"
fi
