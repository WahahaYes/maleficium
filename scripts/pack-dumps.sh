#!/bin/sh
# pack-dumps.sh <dumps dir> <out dir> -- pack the latexml format dumps that
# `maleficium-engine dump` wrote (plain, latex, texlive version) into
# <out>/dumps-<dumps key>.tar.gz plus its .sha256, the dumps assets of the
# engine release (.github/workflows/engine.yml). Reproducible: sorted names,
# zero mtimes and owners and gzip -n, so equal dumps pack to equal bytes. The
# stamp stays out: whoever unpacks writes their own. Prints the archive path.
# Needs GNU tar (the Linux CI runners).
# POSIX sh.
set -eu
unset CDPATH
ROOT=$(cd -- "$(dirname -- "$0")/.." && pwd -P)

die() { echo "pack-dumps: $1" >&2; exit 1; }
[ $# -eq 2 ] || die "usage: pack-dumps.sh <dumps dir> <out dir>"
key=$(sh "$ROOT/scripts/dumps-key.sh") || die "cannot read the dumps key"
mkdir -p "$2"
out=$(cd -- "$2" && pwd -P)
cd -- "$1" || die "no dumps dir $1"
set -- plain.*.dump.txt latex.*.dump.txt texlive.*.version
for f; do [ -f "$f" ] || die "missing $f in $(pwd -P)"; done
name=dumps-$key.tar.gz
tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -cf "$out/dumps-$key.tar" "$@"
gzip -n -9 -f "$out/dumps-$key.tar"
(cd "$out" && sha256sum "$name" >"$name.sha256")
printf '%s\n' "$out/$name"
