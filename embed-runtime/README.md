# embed-runtime

Everything Maleficium copies into an exported paper or into a user's project lives here, under one licence: [MIT No Attribution](LICENSE) (MIT-0). The rest of Maleficium is AGPL-3.0. Keeping this code separate means a paper you publish carries no licence obligations from the tool that made it.

- `reader/`: the reader page's script, styles and mark, inlined into every exported bundle, and `widget-frame.js`, the script the exporter adds to each widget's page.
- `schemas/`: the JSON Schema and TypeScript types of the bundle manifest, generated from `src-tauri/core/src/bundle/manifest.rs`.
- `tex/`: `maleficium-interactive.sty`, copied into every new project through the templates, and `maleficium-interactive.sty.rhai`, the binding the HTML converter loads in its place (not copied into projects).

## The boundary

- Code here imports nothing from outside this folder.
- The app embeds this code with `include_str!`/`include_bytes!` and writes no script or style of its own into a bundle. `src-tauri/core/tests/embed_boundary.rs` checks the exporter.
- Contributions here are accepted under MIT-0. Moving code in from the rest of the repo relicenses it, so move only code whose authors agree to MIT-0.
