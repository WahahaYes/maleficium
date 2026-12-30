#!/bin/sh
# Make a scratch playground of projects to open in the app by hand:
#   <dir>/<paper>     a copy of each real paper in e2e/fixtures/vendored
#   <dir>/interactive-paper
#                     a copy of the e2e/fixtures/playground interactive paper
#                     (its own widget folders and those of examples/widgets, in
#                     figures of every kind, restyled by reader.css; media
#                     provenance in its NOTICE). It holds a copy of
#                     maleficium-interactive.sty, as a project made from a
#                     template does. File > Preview in Browser shows the
#                     widgets.
#   <dir>/<template>  one project per built-in template, with every shared file
# <dir> defaults to playground/ in the repo root, which git ignores.
# A project folder that already exists is left alone, so edits survive a
# rerun; delete it to get a fresh copy.
# Usage: sh scripts/playground.sh [<dir>]
# POSIX sh.
set -eu
unset CDPATH
ROOT=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
TEMPLATES="$ROOT/crates/mfw-project/templates"
PACKAGE="$ROOT/embed-runtime/tex/maleficium-interactive.sty"
DEST=${1:-"$ROOT/playground"}
mkdir -p "$DEST"

add() { # <name> <source dir> [<another file>...]
    dest="$DEST/$1" src=$2
    shift 2
    if [ -e "$dest" ]; then
        echo "playground: kept $dest (exists)"
        return
    fi
    mkdir "$dest"
    cp -R "$src/." "$@" "$dest/"
    rm -f "$dest/fixture.json"
    echo "playground: made $dest"
}

add interactive-paper "$ROOT/e2e/fixtures/playground"
for w in "$ROOT"/examples/widgets/*/; do
    name=$(basename "$w")
    [ -e "$DEST/interactive-paper/widgets/$name" ] \
        || cp -R "${w%/}" "$DEST/interactive-paper/widgets/$name"
done
[ -e "$DEST/interactive-paper/maleficium-interactive.sty" ] \
    || cp "$PACKAGE" "$DEST/interactive-paper/"
for p in "$ROOT"/e2e/fixtures/vendored/*/; do
    add "$(basename "$p")" "$p"
done
for t in "$TEMPLATES"/*/; do
    name=$(basename "$t")
    [ "$name" = shared ] || add "$name" "$t" "$TEMPLATES"/shared/* "$PACKAGE"
done
