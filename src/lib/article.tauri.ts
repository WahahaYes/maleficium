// article.tauri.ts — the in-app article over Tauri.
//
// The `article_open` command shelves the page of the last compile under a
// token, served by the `maleficium-article` scheme. The frame loads that URL rather
// than a srcdoc, which would run the page under the window's CSP.

import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import type { ArticleAnchor, ArticleBuildParams } from './generated/api';

/** The scheme `src-tauri/src/article.rs` registers. */
const ARTICLE_SCHEME = 'maleficium-article';

/**
 * Open a project's article: the frame URL of its page
 * (`http://<scheme>.localhost/<token>` on Windows) and its heading anchors.
 */
export async function openArticle(
  params: ArticleBuildParams,
): Promise<{ src: string; anchors: ArticleAnchor[] }> {
  const opened = await invoke<{ token: string; anchors: ArticleAnchor[] }>('article_open', {
    params,
  });
  return { src: convertFileSrc(opened.token, ARTICLE_SCHEME), anchors: opened.anchors };
}
