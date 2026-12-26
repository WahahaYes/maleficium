# Building Maleficium from source

Release targets are Linux x86_64 (`.deb` and AppImage), macOS 14 or later on aarch64 and x86_64 (`.dmg`), and Windows x86_64 (NSIS installer). Every build needs network access (npm, crates.io). Run every command from the repo root.

Every route ends in the same script, `scripts/package.sh`, which builds this host's packages into `out/`. Toolchain pins live in `rust-toolchain.toml` and `.nvmrc`.

## On the host

### Toolchain

- Node from `.nvmrc`.
- Rust from `rust-toolchain.toml`: run `rustup toolchain install` in the repo root.
- The engine in `src-tauri/engine` is its own workspace with its own pinned nightly. Run `rustup toolchain install` there too. Building it needs a C and C++ compiler, libclang headers, and a few GB of RAM; set `CARGO_BUILD_JOBS=3` on a small machine.

### Linux

On Ubuntu 24.04 or newer, or Debian 13 or newer, install the packages CI uses: the app's in `scripts/linux-deps.txt`, the engine's in `scripts/linux-engine-deps.txt`.

```sh
cat scripts/linux-deps.txt scripts/linux-engine-deps.txt | xargs sudo apt-get install -y --no-install-recommends
```

The engine links ICU, freetype, fontconfig, graphite2, libpng, libxml2 and libxslt statically (`scripts/engine-env.sh`). The `-dev` packages in the engine's list are build inputs that supply the static archives; `scripts/build-engine.sh` builds the ones they lack (graphite2, libxml2, libxslt) from checksum-pinned releases. The `.deb` needs none of them at run time: it depends only on GTK, libstdc++ and WebKitGTK (`bundle.linux.deb.depends` in `src-tauri/tauri.conf.json`).

On Fedora or Arch, install the [Tauri 2 Linux prerequisites](https://v2.tauri.app/start/prerequisites/#linux), plus git, python3, graphite2 and a static zlib (Fedora: `zlib-ng-compat-static`).

A host build links against the host's glibc. For packages meant for other machines, use CI: it builds on Ubuntu 24.04, the oldest base the packages support, because the bundled Tectonic needs glibc 2.39.

### macOS

Install Xcode Command Line Tools (`xcode-select --install`) and git, plus the engine's libraries from Homebrew (`xargs brew install < scripts/macos-brew.txt`). Build on the architecture you target. The app is ad-hoc signed, which Apple silicon requires before it runs a binary.

### Windows

Install Rust's MSVC toolchain (Visual Studio Build Tools, "Desktop development with C++") and Git Bash. The engine's C libraries come from vcpkg with the static triplet `x64-windows-static`, which links the C runtime in as well, so the engine needs no Visual C++ Redistributable. The ports and their versions are pinned by `src-tauri/engine/vcpkg.json`. Install them into vcpkg's own tree, where the engine's build scripts look (`VCPKG_ROOT` set to your vcpkg checkout): `vcpkg install --triplet x64-windows-static --x-manifest-root=src-tauri/engine --x-install-root=$VCPKG_ROOT/installed`. The build also needs `VCPKGRS_TRIPLET=x64-windows-static` and `TECTONIC_DEP_BACKEND=vcpkg`, as in `.github/actions/vcpkg/action.yml`. Git Bash has no `make`: where this page says `make fetch-engine` or `make build-engine`, run `sh scripts/fetch-engine.sh` or `sh scripts/build-engine.sh`.

### Build

```sh
npm ci
make fetch-engine
sh scripts/package.sh             # packages land in out/
```

`make fetch-engine` puts `maleficium-engine` in `src-tauri/binaries/` and latexml's format dumps in `src-tauri/resources/dumps/`, which the app bundles as resources. The engine holds Tectonic and latexml, pinned by `src-tauri/engine/Cargo.lock`, and a vendored SyncTeX parser. It is the app's only sidecar. CI builds both for every engine key (`scripts/engine-key.sh`) and dumps key (`scripts/dumps-key.sh`: one latexml version and the TeX files pinned in `pins.toml`) and publishes them on the `engine` release. `scripts/fetch-engine.sh` downloads this checkout's pair from there, checks their checksums, and keeps them in `~/.cache/maleficium/engines/`, which every checkout shares; a cached pair needs no network. When the release lacks the key, it takes the artifacts of the current branch's CI run if `gh` is signed in, else it exits 3.

`make build-engine` builds both from source instead (36-65 min, a few GB of RAM, the toolchain and libraries above) and smoke-tests the engine. It installs the TeX files it needs in the folder `scripts/tex-dir.sh` prints, a 1.5 GB download (3.1 GB on disk) that every checkout shares; `MFW_TEX` names another folder. An unchanged key is not rebuilt.

`package.sh` refuses to run without the engine or the dumps. The installed engine finds the dumps in the app's resources; `--dumps` or `MALEFICIUM_DUMP_DIR` points it elsewhere.

### Generated files

Every build output has a tier, a fresh size, and a command that removes it:

| Path | Tier | Fresh size | Rebuild |
| --- | --- | --- | --- |
| `src-tauri/binaries/` | input, pinned by `scripts/engine-key.sh` | 114 MB | `make fetch-engine` |
| `src-tauri/resources/dumps/` | input, pinned by `scripts/dumps-key.sh` | 3 MB | `make fetch-engine` |
| `~/.cache/maleficium/engines/` | cache, one directory per key | 114 MB per engine key | `make fetch-engine` |
| `io.github.wahahayes.maleficium.dev/` in the system's cache folder | cache, one directory per checkout | ~25 MB each | the next debug compile |
| `maleficium-tex/` in the system's local app-data folder | input, pinned by `pins.toml`, one directory per pin, shared by every checkout | 3.1 GB | the next compile (1.5 GB to download) |
| `node_modules/` | cache | ~480 MB | `npm ci` (~15 s warm) |
| `target/`, `src-tauri/engine/target/` | cache | ~1.6 GB after `cargo check` | rebuilt on demand |
| `e2e/fixtures/`, `examples/` | input (tracked) | 5 MB / 8 MB | `git checkout` (media bits: `python3 e2e/fixtures/gen-media.py`) |
| `dist/` | intermediate | — | `npm run build` (before every `tauri build`) |
| `out/` | intermediate | — | `sh scripts/package.sh` (CI app legs: ~11–32 min per OS) |
| `coverage/` | intermediate | — | `npx vitest run --coverage` |

`npm run clean` removes the intermediates; `npm run clean-cache` also removes the caches (`--all` removes `target/` and `node_modules` outright; `--dry-run` sizes first). Neither touches the pinned inputs above.

`maleficium-engine convert` needs no TeX installation: it finds every file latexml asks for in the folder of TeX files. `e2e/convert-run.sh` proves this with the host TeX hidden and the network off.

On Linux, `package.sh` repacks the AppImage without the `libwayland-*` libraries the bundler copies in. They clash with a newer host Mesa and leave the window blank.

## Checking

```sh
npm run check                     # lint, format, types, vitest, cargo fmt/clippy/test
python3 e2e/package-smoke.py out  # install out/'s packages and prove they run
```

`package-smoke.py` installs the packages the way a user would, compiles through the installed engine, and checks that the app starts and stays up. On Linux it installs them in a fresh container. See [e2e/README.md](../e2e/README.md).

## CI

[`.github/workflows/build.yml`](../.github/workflows/build.yml) runs on pull requests and on pushes to `main`. It skips the jobs a change cannot affect, based on the paths it touches.

- Every run: `lint` (every prek hook), `rust` (fmt, clippy, `make test-rust`, clippy for Windows), `native` (`make test-native`'s steps on Windows and macOS) and `web` (vitest). None but `lint` needs WebKit or the engine; `make test-rust` and `make test-native` run the same tests locally. `make test-rust` starts with `make crate-graph`: `scripts/crate-graph.sh` holds a row per crate with what it may depend on, and a new crate needs one.
- `engine` (`engine.yml`) finds the engine key's binaries and dumps on the `engine` release, or builds them on every OS; `lint`, the app legs, e2e and the papers job fetch them with `scripts/fetch-engine.sh` and never build the engine. A run that builds it packages on every OS and runs e2e and the papers job.
- Each release target builds on its own OS: `package.sh`, then `package-smoke.py`; the Linux leg also clippies the app crate and runs its tests (`cargo test -p maleficium`), which `make test-rust` leaves out. Only toolchain setup differs between them. Each uploads its packages and a screenshot of the smoke launch.
- An e2e job runs `scripts/ci-e2e.sh` on Linux: the export command, end to end.
- The papers job runs `make test-papers` when `embed-runtime/`, mfw-papers, mfw-service, the CLI, the fixtures, the examples or the papers' drivers change.
- A final `ci` job passes only if every job the change needed passed.

[`.github/workflows/release.yml`](../.github/workflows/release.yml) runs when a `vX.Y.Z` tag is pushed. It checks that the tag is on `main` and that the manifests and `CHANGELOG.md` are at X.Y.Z, runs `build.yml` on the tagged commit, and publishes the GitHub release with every package attached and the CHANGELOG section as its notes. A failed run can be rerun from the Actions tab.

## Cutting a release

`main` is protected: changes land only by pull request after the required checks pass. `v*` tags cannot be moved or deleted, and only repository admins can create them.

As changes land, each PR adds its notes under `## Unreleased` at the top of `CHANGELOG.md`. They become the GitHub release notes, so write them for users. Then, from any clean checkout with `npm ci` done:

```sh
sh scripts/release.sh X.Y.Z
```

That command:

1. Cuts `release-X.Y.Z` from `origin/main` in a scratch worktree, leaving your checkout untouched. It bumps the manifests and their lockfiles, renames `## Unreleased` to `## X.Y.Z - <date>`, commits `release X.Y.Z`, pushes, and opens the release PR.
2. Waits for the PR's required checks and merges exactly the commit that was built.
3. Tags the merge commit `vX.Y.Z` and pushes the tag as you.
4. Waits for `release.yml` to publish the release, then prints its URL.

Options and behavior:

- `--notes-file FILE` uses FILE as the notes instead of `## Unreleased`.
- `--no-push` stops after the release commit and keeps the worktree for inspection.
- Rerunning resumes where a run stopped. On a failed check it prints the failing steps and says whether to rerun or fix.
- It refuses a version number written into app source or docs (`scripts/release-meta.py stale`, also run in CI). The app reads its version from `package.json` at build time.

`sh scripts/release.sh build [--out DIR]` builds this checkout's Linux packages on this machine, to smoke with `e2e/package-smoke.py` before a release. It publishes nothing.
