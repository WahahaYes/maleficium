#!/bin/sh
# Test the exported page in Chromium, Firefox and WebKit, which
# `npx playwright install` puts in place. The built maleficium exports the
# pages, with this checkout's engine and the installed TeX files. Arguments go
# to Playwright, such as --project=webkit or part of a test's name.
# POSIX sh.
set -eu
unset CDPATH
cd -- "$(dirname -- "$0")/.."

cargo build -p maleficium
MFW_PROGRAM=$(cd "${CARGO_TARGET_DIR:-target}" && pwd -P)/debug/maleficium
MFW_ENGINE=$(sh scripts/engine-path.sh)
MFW_TEX=$(sh scripts/tex-dir.sh)
export MFW_PROGRAM MFW_ENGINE MFW_TEX
exec npx playwright test --config e2e/playwright.config.ts "$@"
