#!/bin/sh
# The interactive-papers e2e suites, one after another, as CI runs them (the
# e2e job in .github/workflows/build.yml). The default suite list below is
# the one list of them; each e2e/<suite>-run.sh header says what it proves.
# Stops at the first failing suite and exits non-zero.
# Needs what the suites' headers name: the engine and its format dumps
# from scripts/build-engine.sh, python3 with jsonschema, npm ci, Xvfb, and
# openssl. Linux only. It fetches playwright-core's three browsers if missing.
#   sh scripts/ci-e2e.sh [suite...]     default: every suite
# CI_E2E_LOGS=<dir> keeps each suite's output as <suite>.log (default: a temp
# dir, removed on exit); CI_E2E_TIMEOUT caps each suite in seconds (1800).
# POSIX sh.
set -eu
unset CDPATH
ROOT=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
cd "$ROOT"

die() { echo "ci-e2e: $1" >&2; exit 1; }
say() { echo "ci-e2e: $1"; }

[ "$(uname -s)" = Linux ] || die "the suites run on Linux only"
# The suites, in order.
[ $# -gt 0 ] || set -- export interactive poster approval liveeq params cli-export
for s in "$@"; do
    [ -f "e2e/$s-run.sh" ] || die "no suite e2e/$s-run.sh"
done

if [ -n "${CI_E2E_LOGS:-}" ]; then
    LOGS=$CI_E2E_LOGS
    mkdir -p "$LOGS"
else
    LOGS=$(mktemp -d "${TMPDIR:-/tmp}/ci-e2e-XXXXXX")
    trap 'rm -rf "$LOGS"' EXIT
fi
TIMEOUT=${CI_E2E_TIMEOUT:-1800}

# Headless Firefox has no WebGL without a display, so the model widget in the
# reader run would end in error. With no display (a CI runner), run each
# suite under its own virtual one; the poster run still starts its own Xvfb.
if [ -n "${DISPLAY:-}" ]; then
    on_display() { "$@"; }
else
    command -v xvfb-run >/dev/null 2>&1 || die "no display and no xvfb-run: install xvfb"
    on_display() { xvfb-run -a "$@"; }
fi

# The engine the suites compile with is target/debug/maleficium-engine, which
# cargo's build script (tauri-build) copies from src-tauri/binaries/ when that
# file changes; the copy wins over binaries/ afterwards. Build first, then
# check the copy is the engine build-engine.sh installed, not a stale one.
TRIPLE=$(rustc -vV | sed -n 's/^host: //p')
ENGINE="src-tauri/binaries/maleficium-engine-$TRIPLE"
[ -x "$ENGINE" ] || die "no engine at $ENGINE: run scripts/build-engine.sh"
ls src-tauri/resources/dumps/latex.*.dump.txt >/dev/null 2>&1 \
    || die "no format dumps in src-tauri/resources/dumps: run scripts/build-engine.sh"
say "building the app and sidecar"
cargo build -q --manifest-path src-tauri/Cargo.toml --bin maleficium-mcp --bin maleficium \
    || die "cannot build the app and sidecar"
COPY="${CARGO_TARGET_DIR:-$ROOT/src-tauri/target}/debug/maleficium-engine"
if [ -e "$COPY" ]; then
    cmp -s "$COPY" "$ENGINE" || die "$COPY differs from $ENGINE: touch $ENGINE and rebuild"
fi
say "engine: $(sha256sum "$ENGINE" | cut -c1-16)"

# The browser builds the installed playwright-core drives: only the missing
# ones download, so a playwright-core bump brings its browsers along.
npx --no-install playwright-core install chromium firefox webkit >/dev/null \
    || die "cannot install playwright-core's browsers: run npm ci"

for s in "$@"; do
    log="$LOGS/$s.log"
    say "$s: running (log $log)"
    start=$(date +%s)
    # The suite's status, past the tee that streams its output.
    # (|| keeps set -e from ending the group before the status is written.)
    {
        st=0
        on_display timeout "$TIMEOUT" bash "e2e/$s-run.sh" 2>&1 || st=$?
        echo "$st" >"$LOGS/$s.status"
    } | tee "$log"
    status=$(cat "$LOGS/$s.status")
    oks=$(grep -c '^ok: ' "$log" || true)
    fails=$(grep -c '^FAIL: ' "$log" || true)
    say "$s: $oks ok, $fails FAIL, exit $status, $(($(date +%s) - start))s"
    [ "$status" -eq 0 ] || die "$s failed"
done
say "all suites passed: $*"
