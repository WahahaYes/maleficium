#!/bin/sh
# Warn when the dev loop may run stale artifacts: a debug app binary older
# than the sources, or a missing or stale engine for this host. With --all, also
# compare the packaged frontend dist against the sources (release builds).
# With --strict, a missing engine exits 1 instead of warning.
# Default mode always exits 0: the toolchain rebuilds what it can; these
# warnings exist so a stale-looking run is diagnosed in seconds.
# POSIX sh (npm runs scripts under sh/dash).
set -eu
unset CDPATH
ROOT=$(cd -- "$(dirname -- "$0")/.." && pwd)
BIN="$ROOT/target/debug/maleficium"
ALL=0
STRICT=0
for arg in "$@"; do
    case "$arg" in
        --all) ALL=1 ;;
        --strict) STRICT=1 ;;
    esac
done

warn() { printf '%s\n' "$1" >&2; }

newer_than() {
    ref="$1"
    shift
    for root in "$@"; do
        [ -e "$root" ] || continue
        if [ -f "$root" ]; then
            [ "$root" -nt "$ref" ] && printf '%s\n' "$root"
        else
            find "$root" -type f -newer "$ref" 2>/dev/null || true
        fi
    done
}

if [ ! -x "$BIN" ]; then
    warn "freshness: no debug app binary yet ($BIN missing) — the first dev:desktop build creates it."
else
    # shellcheck disable=SC2046
    stale=$(newer_than "$BIN" "$ROOT/src" "$ROOT/src-tauri/src" "$ROOT/src-tauri/cli" "$ROOT/src-tauri/core" "$ROOT/src-tauri/mcp" "$ROOT/src-tauri/structure" "$ROOT/src-tauri/events" "$ROOT/src-tauri/index" "$ROOT/src-tauri/templates" "$ROOT/embed-runtime" "$ROOT/Cargo.toml" "$ROOT/Cargo.lock" "$ROOT/src-tauri/Cargo.toml" "$ROOT/src-tauri/tauri.conf.json" "$ROOT/src-tauri/capabilities" "$ROOT/src-tauri/build.rs" "$ROOT/package.json" "$ROOT/vite.config.ts" "$ROOT/tsconfig.json" "$ROOT/index.html" | head -n 10)
    if [ -n "$stale" ]; then
        warn "freshness WARN: sources newer than $BIN — tauri dev rebuilds, but if the app looks stale: stop, rebuild, restart, retest. Newest:"
        warn "$stale"
    else
        echo "freshness: app binary newer than sources."
    fi
fi

engine=$(sh "$ROOT/scripts/engine-path.sh" 2>/dev/null) || engine=""
if [ -z "$engine" ]; then
    warn "freshness: no engine build for this host — cannot verify the engine; compile fails honestly if it is missing."
elif [ ! -x "$engine" ]; then
    warn "freshness ERROR: engine missing or not executable: $engine — run: make fetch-engine"
    if [ "$STRICT" -eq 1 ]; then exit 1; fi
elif [ "$(cat "$(dirname "$engine")/.engine-stamp" 2>/dev/null)" != "$(sh "$ROOT/scripts/engine-key.sh" 2>/dev/null)" ]; then
    warn "FRESHNESS WARN: the engine is not this checkout's engine key — run: make fetch-engine"
else
    echo "freshness: engine matches this checkout's key."
fi

if [ "$ALL" -eq 1 ]; then
    if [ ! -f "$ROOT/dist/index.html" ]; then
        warn "freshness: dist/index.html missing — npm run build creates it (tauri build runs it first)."
    else
        # shellcheck disable=SC2046
        stale_dist=$(newer_than "$ROOT/dist/index.html" "$ROOT/src" "$ROOT/index.html" | head -n 10)
        if [ -n "$stale_dist" ]; then
            warn "freshness WARN: sources newer than dist/ — packaging now would ship stale UI; run npm run build first. Newest:"
            warn "$stale_dist"
        else
            echo "freshness: dist newer than sources."
        fi
    fi
fi
exit 0
