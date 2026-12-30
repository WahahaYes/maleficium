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
tests="-p mfw-service --test service"
# The built app is tested on Linux only.
if [ "$(uname -s)" = Linux ]; then
    tests="$tests -p maleficium --test program"
fi
# Each engine takes about 230 MB.
# shellcheck disable=SC2086 # one word for each option
exec cargo test $tests -- --test-threads=4 "$@"
