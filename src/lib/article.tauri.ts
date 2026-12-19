// article.tauri.ts — desktop frame URL for the in-app article.
//
// The `articleBuild` operation shelves the page under a token, served by the
// `maleficium-article` scheme. The frame loads that URL rather than a
// srcdoc, so the page runs under its own CSP meta, not the window's.

import { convertFileSrc } from '@tauri-apps/api/core';

/** The scheme `src-tauri/src/article.rs` registers. */
export const ARTICLE_SCHEME = 'maleficium-article';

/** The frame URL of a shelved page (`http://<scheme>.localhost/` on Windows). */
export function articleSrc(token: string): string {
  return convertFileSrc(token, ARTICLE_SCHEME);
}
