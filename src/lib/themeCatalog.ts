// themeCatalog.ts — the bundled themes, by name.
//
// One entry per file under src/assets/themes/; sources inline at build
// so themes resolve offline with no fetch.

import catppuccinLatte from '../assets/themes/catppuccin-latte.jsonc?raw';
import catppuccinMocha from '../assets/themes/catppuccin-mocha.jsonc?raw';
import githubDark from '../assets/themes/github-dark.jsonc?raw';
import githubLight from '../assets/themes/github-light.jsonc?raw';
import nord from '../assets/themes/nord.jsonc?raw';
import solarizedLight from '../assets/themes/solarized-light.jsonc?raw';

export const THEME_CATALOG = [
  /** `id` is the value stored in AppearancePrefs.accent. */
  { id: 'catppuccin-latte', name: 'Catppuccin Latte', source: catppuccinLatte },
  { id: 'catppuccin-mocha', name: 'Catppuccin Mocha', source: catppuccinMocha },
  { id: 'github-dark', name: 'GitHub Dark', source: githubDark },
  { id: 'github-light', name: 'GitHub Light', source: githubLight },
  { id: 'nord', name: 'Nord', source: nord },
  { id: 'solarized-light', name: 'Solarized Light', source: solarizedLight },
];
