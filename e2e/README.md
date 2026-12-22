# e2e — end-to-end harnesses

These scripts check the built app and its automation sidecar from the outside. They are test code and never ship in the app bundle. Run every command from the repo root.

## Finding and running a harness

Each harness is a script or folder in this directory. Shared helpers sit beside them.

Each script's header comment or docstring says what it proves, what it needs, and how to run it. Read it before running the script. Shell harnesses take no arguments. They print `ok:` or `FAIL:` per check and exit non-zero when a check misses.

Most harnesses drive `maleficium-cli --mcp` over stdio and build it first. Those that compile through the engine need `make fetch-engine` to have run.

`make test-papers` compiles, checks and exports the papers of `fixtures/interactive/` through the engine (`src-tauri/core/tests/papers.rs`, bundles in `target/papers-bundles/`), with the sample runtimes installed, runs `reader-run.mjs` and `wasm-cells.mjs` over them and `article-run.mjs` and `article-frame-run.mjs` over the playground paper's pages (`fixtures/playground/`), then `papers-run.py --brief`. Beside each paper's two exports it writes `article.html`, the page the app's Article tab loads.

## Display

Harnesses that open the app or a webview start their own Xvfb display, so they run beside a dev app. Their headers name the display and port variables to move them. `package-smoke.py` on Linux runs under Xvfb in Docker.

The browser suites run headless, but headless Firefox has no WebGL without a display. Run them under `xvfb-run -a` on a machine with no display, as the `papers` job in `build.yml` runs `make test-papers`.

## In CI

The `e2e` job in `.github/workflows/build.yml` runs `scripts/ci-e2e.sh` on Linux. That script lists its suites, and its header says what they need and how to run one locally. It works the same way locally once `make fetch-engine` has run. Other jobs in `build.yml` run further harnesses; read it for which.

## Reading the app's event log

The app records every event as JSONL, one object per line, truncated at each launch:

```sh
L="${XDG_DATA_HOME:-$HOME/.local/share}/io.github.wahahayes.maleficium/maleficium-log/events.jsonl"
cat "$L"                                  # the whole run
grep '"action":"compile.finish"' "$L"     # one kind of event
```

Match on `event.action` rather than the message text. Harnesses that launch the app give it a scratch `HOME`, so read the log under that `HOME` instead.

## Conventions

- Harnesses find the repo root from their own path. No hardcoded absolute paths.
- Output goes to the OS temp dir (caches and run results may go to `/var/tmp`) and is never committed.
- Never commit large fixtures: reuse `e2e/fixtures/simple/` or generate into the temp dir at runtime. Harnesses copy fixtures to a scratch dir and never write to them.
- Real papers live in `e2e/fixtures/vendored/`; see its README before adding one.
- Name tests for what they check, not for when they were written.
