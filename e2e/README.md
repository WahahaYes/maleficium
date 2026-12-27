# e2e — end-to-end harnesses

These scripts check the built app and its automation sidecar from the outside. They are test code and never ship in the app bundle. Run every command from the repo root.

## Finding and running a harness

Each harness is a script or folder in this directory. Shared helpers sit beside them.

Each script's header comment or docstring says what it proves, what it needs, and how to run it. Read it before running the script.

`make test-papers` compiles, checks and exports the papers of `fixtures/interactive/` through the engine, and compiles every built-in template (`crates/mfw-service/tests/papers.rs`, bundles in `target/papers-bundles/`), runs `reader-run.mjs` over them, and `article-run.mjs` and `article-frame-run.mjs` over the playground paper's pages (`fixtures/playground/` with the folders of `examples/widgets/`), then `papers-run.py --brief`.

## Display

Harnesses that open the app or a webview start their own Xvfb display, so they run beside a dev app. Their headers name the display and port variables to move them. `package-smoke.py` on Linux runs under Xvfb in Docker.

The browser suites run headless, but headless Firefox has no WebGL without a display. Run them under `xvfb-run -a` on a machine with no display, as the `papers` job in `build.yml` runs `make test-papers`.

## In CI

In `.github/workflows/build.yml` the `papers` job runs `make test-papers`, and each `app` leg runs `package-smoke.py` on the packages it built.

## Conventions

- Harnesses find the repo root from their own path. No hardcoded absolute paths.
- Output goes to the OS temp dir (caches and run results may go to `/var/tmp`) and is never committed.
- Never commit large fixtures: reuse `e2e/fixtures/simple/` or generate into the temp dir at runtime. Harnesses copy fixtures to a scratch dir and never write to them.
- Real papers live in `e2e/fixtures/vendored/`; see its README before adding one.
- Name tests for what they check, not for when they were written.
