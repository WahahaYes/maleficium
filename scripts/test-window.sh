#!/bin/sh
# Test the app's window: the built app runs on a display of its own, driven by
# WebKit's WebDriver (`apt install webkitgtk-webdriver xvfb`), with this
# checkout's engine and the installed TeX files. MFW_PROGRAM names another
# built app, such as the one of a package, to test in its place. Arguments go
# to Playwright, such as -g and part of a test's name. Linux only.
# POSIX sh.
set -eu
unset CDPATH
cd -- "$(dirname -- "$0")/.."

if [ -z "${MFW_PROGRAM:-}" ]; then
    # Unlike cargo's own, this build holds the window's page.
    npm run --silent tauri build -- --debug --no-bundle
    MFW_PROGRAM=$(cd "${CARGO_TARGET_DIR:-target}" && pwd -P)/debug/maleficium
fi
MFW_ENGINE=$(sh scripts/engine-path.sh)
MFW_TEX=$(sh scripts/tex-dir.sh)
export MFW_PROGRAM MFW_ENGINE MFW_TEX
exec xvfb-run -a -s '-screen 0 1400x900x24' dbus-run-session -- \
    npx playwright test --config e2e/window.config.ts "$@"
