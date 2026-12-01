#!/bin/bash
# Document params over bridge protocol 2: the reader's relay between widget
# frames, in Chromium, Firefox and WebKit. e2e/params-run.mjs says what it
# checks. Needs playwright-core's three browsers; no engine or compile.
set -euo pipefail
DEVROOT="$(cd "$(dirname "$0")/.." && pwd)"
timeout 300 node "$DEVROOT/e2e/params-run.mjs"
