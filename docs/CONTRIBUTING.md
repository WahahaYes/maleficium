# Contributing to Maleficium

Thanks for helping. This page covers setup, the checks every change must pass, and the house rules for code, comments, and commits.

## Setup

Install the toolchain and system packages listed in [BUILDING.md](BUILDING.md), then:

```sh
npm ci
make fetch-engine              # the bundled engine (Tectonic, latexml, SyncTeX) and its format dumps
npm run dev:desktop            # the app, with hot reload
```

`npm run dev:desktop` picks a free port, so several checkouts can run side by side.

A debug build keeps its data and cache apart from an installed app's: one folder per checkout under `io.github.wahahayes.maleficium.dev/` in the system's app-data and cache folders, so a new checkout starts empty. To choose the folder, pass `--data-dir <dir>` or set `MFW_DATA_DIR`; `npm run dev:desktop` reads the variable. `--cache-dir <dir>` or `MFW_CACHE_DIR` moves the cache alone. The TeX files are apart from both: every checkout and the installed app share one folder, which the first compile installs (1.5 GB to download, 3.1 GB on disk). `--tex <dir>` or `MFW_TEX` names another. A folder you make yourself must hold the `SHA256SUM` file of its Tectonic bundle, as the installed one does.

`sh scripts/playground.sh` fills an ignored `playground/` with projects to open by hand: one per built-in template, plus the sample papers of `e2e/fixtures/`. It keeps projects that already exist; delete one to get a fresh copy. See [scripts/playground.sh](../scripts/playground.sh).

Recommended: `prek install` (prek shims the `pre-commit` command) runs the formatters, linters, type checks and a gitleaks secret scan on each commit, and checks each commit message. False positives go in `.gitleaks.toml`.

## Before you commit

Run these from the repo root:

```sh
npm run check     # types, lint, format, cargo fmt and clippy
npm run build     # the production frontend build
make test         # the tests, with the real engine and TeX files
make test-page    # the tests of the exported page, for a change to it
make test-window  # the tests of the app's window, for a change to it (Linux)
```

[BEHAVIORS.md](BEHAVIORS.md) lists what Maleficium promises and names the test files that prove each entry. [RELEASE-CHECKS.md](RELEASE-CHECKS.md) has what is looked at by hand before a release. A new case goes into the test of its behavior. `sh scripts/test.sh <name>` runs only the tests with that in their name. The tests download nothing: they need the engine of `make fetch-engine` and the TeX files, which the first compile in the app installs. On Linux they also start the built app, on a display of their own: that needs `xvfb-run`, from the package `xvfb`.

`make test-page` exports the papers of `e2e/papers/` with the built app and opens the pages in Chromium, Firefox and WebKit. Get those once with `npx playwright install`. Words after `sh scripts/test-page.sh` go to Playwright: `--project=webkit -g print` runs the tests with "print" in their name in one browser.

`make test-window` builds the app and uses its window on a display of its own, as a user would. The tests type, click and look through WebDriver, from the package `webkitgtk-webdriver` (`webkit2gtk-driver` before Ubuntu 26.04). A test that fails leaves a picture of the window in `target/window-tests/results`. Words after `sh scripts/test-window.sh` go to Playwright too.

A GUI change is not confirmed until someone has clicked through it in the real app on a desktop.

## Commits

One concern per commit, with a single-line message: lowercase, no prefix, no trailing period.

- Good: `associate latex main file`, `restore dpr-folded preview scale`
- Bad: `feat: associate main file`, `fix preview scale bug`, two concerns in one commit

No trailers such as `Co-Authored-By`; the commit-msg hook rejects them. `package.json` and `package-lock.json` always change in the same commit. Release commits are `release X.Y.Z` (see [BUILDING.md](BUILDING.md)).

## Code comments

A comment says what the code does now, in a line or two. It does not mention earlier versions, bug fixes, dates, tickets, or other files. That history belongs in commits and issues.

## No legacy code

Before 1.0 there is nothing to stay backward compatible with. When a behavior moves, the old path is deleted in the same change: no fallbacks, aliases, re-exports, or `@deprecated` shims.

Fallbacks that keep the app working on a supported setup are fine, such as copy-then-delete across devices or a download when there is no native save dialog.

## License

Maleficium is AGPL-3.0, and contributions are accepted under the same license. The exception is [embed-runtime/](../embed-runtime/README.md), the code that ships inside papers and projects: it is MIT-0, contributions there are accepted under MIT-0, and nothing in it may import or copy code from outside it. Bundled third-party files (themes, engine binaries) need a compatible license and an entry in [NOTICE](../NOTICE).

## Templates

Built-in templates live in `crates/mfw-project/templates/` and are CC0. See [crates/mfw-project/templates/README.md](../crates/mfw-project/templates/README.md) for how to add one.

## Styling

Style only through theme tokens: palette keys, spacing multipliers, and the shape scale. No hardcoded colors, hand-written shadows, or custom CSS (the one exception is the SyncTeX highlight in `src/App.css`). Depth comes from divider borders and the flat shadow scale, not elevation.

Appearance settings flow through `AppearancePrefs` into the theme factory. The bundled themes are the `THEMES` table in `src/lib/theme.ts`: a new one is a row, credited in `NOTICE`.

## Build caches

Rust build caches grow without limit. `npm run clean` removes the intermediates (`dist/`, `out/`); `npm run clean-cache` also removes the caches (cargo incremental sessions). Either takes `-- --dry-run` to see sizes first; `clean-cache -- --all` removes the target dirs and `node_modules` outright. The engine sidecar and format dumps are pinned inputs: clean never touches them. See "Generated files" in [BUILDING.md](./BUILDING.md).
