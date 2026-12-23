#!/bin/sh
# crate-graph.sh -- check what each workspace crate depends on.
# One row per crate: its name, the crates it must not reach even through
# another crate, and for a pure crate the only ones it may name itself.
# Dev and build dependencies do not count.
# POSIX sh.
set -eu
unset CDPATH
cd -- "$(dirname -- "$0")/.."

TABLE='mfw-structure|maleficium-events maleficium-core mfw-cli notify dirs tokio tauri rmcp wry|regex serde schemars ts-rs typed-path
maleficium-events|maleficium-core mfw-cli tauri|
maleficium-core|mfw-cli tauri rmcp tokio|
mfw-cli|tauri|
maleficium||'

# The names of the crates `cargo tree` lists, one per line.
crates() {
    out=$(cargo tree -e normal --target all --prefix none -f '{p}' "$@")
    printf '%s\n' "$out" | sed 's/ .*//; /^$/d' | sort -u
}
has() { printf '%s\n' "$1" | tr ' ' '\n' | grep -qxF -- "$2"; }
fail() { echo "crate-graph: $*" >&2; bad=1; }
bad=0

members=$(crates --workspace --depth 0)
for crate in $members; do
    row=$(printf '%s\n' "$TABLE" | grep "^$crate|") || { fail "$crate has no row in scripts/crate-graph.sh"; continue; }
    denied=$(echo "$row" | cut -d'|' -f2)
    allowed=$(echo "$row" | cut -d'|' -f3)
    reached=$(crates -p "$crate")
    for dep in $denied; do
        ! has "$reached" "$dep" || fail "$crate must not reach $dep (cargo tree -p $crate -i $dep)"
    done
    [ -n "$allowed" ] || continue
    direct=$(crates -p "$crate" --depth 1)
    for dep in $direct; do
        has "$crate $allowed" "$dep" || fail "$crate may not depend on $dep"
    done
done
exit "$bad"
