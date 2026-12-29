// article.tauri.ts — the in-app article over Tauri.
//
// The `article_open` command has the `maleficium-article` scheme serve the
// folder of the page under a token. The frame loads that URL rather than a
// srcdoc, which would run the page under the window's CSP.

import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import type { ExportPreviewParams } from './generated/api';
import { mainOf, type ProjectFile } from './projectFile';

/** The scheme `src-tauri/src/article.rs` registers. */
const ARTICLE_SCHEME = 'maleficium-article';

/**
 * The address of the page of `main`'s last compile, once it is made: the
 * same one each time (`http://<scheme>.localhost/<token>/index.html` on Windows).
 */
export async function openArticle(main: ProjectFile): Promise<string> {
  const params: ExportPreviewParams = { ...mainOf(main), open: false };
  const token = await invoke<string>('article_open', { params });
  return `${convertFileSrc(token, ARTICLE_SCHEME)}/index.html`;
}
