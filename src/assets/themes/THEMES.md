# Vendored VSCode color themes

Third-party VSCode color themes, each under the MIT licence. The full licence texts are in `LICENSES/`, one per upstream repository.

Files are kept as upstream ships them, which is JSONC with comments and trailing commas. `src/lib/vscodeTheme.ts` reads them, and decides dark or light from the background's luminance. Each file is registered in `src/lib/themeCatalog.ts`.

| File | Source | Pin | License |
| --- | --- | --- | --- |
| nord.jsonc | nordtheme/visual-studio-code `develop` themes/nord-color-theme.json | c67473a | MIT © 2016-present Sven Greb |
| solarized-light.jsonc | braver/vscode-solarized `master` themes/braver-solarized-light-with-workbench-color-theme.json | 78c9177 | MIT © 2024 Koen Lageveen |
| github-dark.jsonc | official vsix GitHub/github-vscode-theme 6.3.5 via open-vsx (repo primer/github-vscode-theme, MIT) | vsix-6.3.5 | MIT © 2020 Primer |
| github-light.jsonc | official vsix GitHub/github-vscode-theme 6.3.5 via open-vsx (repo primer/github-vscode-theme, MIT) | vsix-6.3.5 | MIT © 2020 Primer |
| catppuccin-mocha.jsonc | official vsix Catppuccin/catppuccin-vsc 3.19.0 via open-vsx (shipped LICENSE is MIT) | vsix-3.19.0 | MIT © 2021 Catppuccin |
| catppuccin-latte.jsonc | official vsix Catppuccin/catppuccin-vsc 3.19.0 via open-vsx (shipped LICENSE is MIT) | vsix-3.19.0 | MIT © 2021 Catppuccin |

Only the color theme JSON is vendored. For GitHub and Catppuccin, whose themes are generated at build time, the file is taken from the published extension.
