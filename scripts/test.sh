#!/bin/sh
# Run the tests with this checkout's engine and the installed TeX files, which
# scripts/fetch-engine.sh and the first compile put in place. Arguments go to
# the test program, such as part of a test's name.
# POSIX sh.
set -eu
unset CDPATH
cd -- "$(dirname -- "$0")/.."

MFW_ENGINE=$(sh scripts/engine-path.sh)
MFW_TEX=$(sh scripts/tex-dir.sh)
export MFW_ENGINE MFW_TEX
# Each engine takes about 230 MB.
exec cargo test -p mfw-service --test service -- --test-threads=4 "$@"
