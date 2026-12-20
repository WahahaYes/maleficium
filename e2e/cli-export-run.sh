#!/bin/bash
# Headless CLI export test: runs `maleficium-cli export` without a display,
# compiling a small fixture and checking the bundle has index.html,
# manifest.json, paper.pdf (folder profile) or a single index.html
# (single-file profile). Exit codes: 0 success, 1 compile failure,
# 2 usage error, 3 warnings with --deny-warnings.
set -euo pipefail

DEVROOT="$(cd "$(dirname "$0")/.." && pwd)"
export MFW_ENGINE="${MFW_ENGINE:-$(sh "$DEVROOT/scripts/engine-path.sh")}"
BIN="${CARGO_TARGET_DIR:-$DEVROOT/target}/debug/maleficium-cli"
FIXTURE="$DEVROOT/e2e/fixtures/simple"
SCRATCH="$(mktemp -d /tmp/maleficium-cli-export-XXXXXX)"
trap 'rm -rf "$SCRATCH"' EXIT

fail() { echo "FAIL: $1"; exit 1; }
pass() { echo "ok: $1"; }

cargo build -q --manifest-path "$DEVROOT/Cargo.toml" -p mfw-cli --bin maleficium-cli \
  || fail "cannot build maleficium-cli"
[ -x "$BIN" ] || fail "binary missing after build: $BIN"

# Prepare a clean project copy (the fixture has no maleficium-interactive.sty)
cp -r "$FIXTURE" "$SCRATCH/proj"
cd "$SCRATCH/proj"
git init -q
git add -A
git -c user.email=driver@local -c user.name=driver commit -qm "fixture"
ROOT="$SCRATCH/proj"

# Use the warm engine cache
export MFW_CACHE_DIR="${DRIVER_CACHE:-$HOME/.cache}/io.github.wahahayes.maleficium"
export MFW_DATA_DIR="$SCRATCH/data"

# Unset DISPLAY and WAYLAND_DISPLAY to ensure headless operation
unset DISPLAY
unset WAYLAND_DISPLAY

# Test 1: folder profile export
OUT_FOLDER="$SCRATCH/out-folder"
env -u DISPLAY -u WAYLAND_DISPLAY "$BIN" export "$ROOT" --main main.tex --out "$OUT_FOLDER" \
  || fail "folder profile export failed"

# Check required files exist
[ -f "$OUT_FOLDER/index.html" ] || fail "folder: index.html missing"
[ -f "$OUT_FOLDER/manifest.json" ] || fail "folder: manifest.json missing"
[ -f "$OUT_FOLDER/paper.pdf" ] || fail "folder: paper.pdf missing"
pass "folder profile: index.html, manifest.json, paper.pdf present"

# Test 2: single-file profile export
OUT_SINGLE="$SCRATCH/out-single.html"
env -u DISPLAY -u WAYLAND_DISPLAY "$BIN" export "$ROOT" --main main.tex --out "$OUT_SINGLE" --single-file \
  || fail "single-file profile export failed"

[ -f "$OUT_SINGLE" ] || fail "single-file: output file missing"
# Check it's a single HTML file with the manifest inlined and, with no
# \maleficiumpdflink, no pdf
grep -q 'id="mfw-manifest"' "$OUT_SINGLE" || fail "single-file: manifest not inlined"
! grep -q 'data:application/pdf' "$OUT_SINGLE" || fail "single-file: pdf carried with no link"
pass "single-file profile: self-contained index.html with the manifest and no pdf"

# Test 3: --deny-warnings on a clean fixture (should succeed, no warnings)
OUT_CLEAN="$SCRATCH/out-clean"
env -u DISPLAY -u WAYLAND_DISPLAY "$BIN" export "$ROOT" --main main.tex --out "$OUT_CLEAN" --deny-warnings \
  || fail "--deny-warnings failed on clean fixture"
pass "--deny-warnings succeeds when no warnings"

# Test 4: usage error (missing --main)
if env -u DISPLAY -u WAYLAND_DISPLAY "$BIN" export "$ROOT" --out "$SCRATCH/x" 2>/dev/null; then
    fail "missing --main should be usage error (exit 2)"
else
    code=$?
    [ "$code" -eq 2 ] || fail "missing --main exit code should be 2, got $code"
    pass "missing --main exits with code 2"
fi

# Test 5: usage error (missing --out)
if env -u DISPLAY -u WAYLAND_DISPLAY "$BIN" export "$ROOT" --main main.tex 2>/dev/null; then
    fail "missing --out should be usage error (exit 2)"
else
    code=$?
    [ "$code" -eq 2 ] || fail "missing --out exit code should be 2, got $code"
    pass "missing --out exits with code 2"
fi

# Test 6: usage error (unknown argument)
if env -u DISPLAY -u WAYLAND_DISPLAY "$BIN" export "$ROOT" --main main.tex --out "$SCRATCH/x" --unknown 2>/dev/null; then
    fail "unknown argument should be usage error (exit 2)"
else
    code=$?
    [ "$code" -eq 2 ] || fail "unknown argument exit code should be 2, got $code"
    pass "unknown argument exits with code 2"
fi

# Test 7: compile failure (nonexistent main file)
if env -u DISPLAY -u WAYLAND_DISPLAY "$BIN" export "$ROOT" --main nonexistent.tex --out "$SCRATCH/x" 2>/dev/null; then
    fail "nonexistent main should be compile failure (exit 1)"
else
    code=$?
    [ "$code" -eq 1 ] || fail "nonexistent main exit code should be 1, got $code"
    pass "nonexistent main exits with code 1"
fi

# Test 8: destination inside project is refused
if env -u DISPLAY -u WAYLAND_DISPLAY "$BIN" export "$ROOT" --main main.tex --out "$ROOT/inside" 2>/dev/null; then
    fail "destination inside project should be refused"
else
    code=$?
    [ "$code" -ne 0 ] || fail "destination inside project should fail"
    pass "destination inside project is refused"
fi

# Test 9: --version prints the version and exits 0
out=$(env -u DISPLAY -u WAYLAND_DISPLAY "$BIN" --version) || fail "--version should exit 0"
version=$(sed -n '/^\[workspace.package\]/,/^version/s/^version = "\(.*\)"/\1/p' "$DEVROOT/Cargo.toml")
[ "$out" = "maleficium $version" ] || fail "--version printed '$out', expected 'maleficium $version'"
pass "--version prints the version"

# Test 10: --help exits 0 and names every mode
out=$(env -u DISPLAY -u WAYLAND_DISPLAY "$BIN" --help) || fail "--help should exit 0"
for mode in --mcp export --version --help; do
    grep -qE -- "maleficium-cli (\[options\] )?$mode" <<<"$out" || fail "--help does not name $mode"
done
pass "--help names every mode"

# Test 11: unknown flag exits 2 with the usage on stderr
if env -u DISPLAY -u WAYLAND_DISPLAY "$BIN" --bogus >"$SCRATCH/bogus.out" 2>"$SCRATCH/bogus.err"; then
    fail "--bogus should be usage error (exit 2)"
else
    code=$?
    [ "$code" -eq 2 ] || fail "--bogus exit code should be 2, got $code"
    grep -q -- "--bogus" "$SCRATCH/bogus.err" || fail "--bogus error does not name the argument"
    grep -q "^usage: maleficium-cli" "$SCRATCH/bogus.err" || fail "--bogus does not print the usage on stderr"
    [ ! -s "$SCRATCH/bogus.out" ] || fail "--bogus wrote to stdout"
    pass "--bogus exits 2 with the usage on stderr"
fi

echo ""
echo "CLI EXPORT TESTS PASSED"
exit 0
