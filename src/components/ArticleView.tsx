// ArticleView.tsx — the Article tab body.
//
// The page Preview in Browser shows, without its PDF link, in a sandboxed
// frame (ARTICLE_SANDBOX; lib/article.ts says why it cannot call the app). The
// frame loads the page from its own URL (the `maleficium-article` scheme), never
// as srcdoc: a srcdoc inherits the window's CSP, which refuses the reader's
// inline script, so nothing would mount. From its URL the page and its widgets
// run as they do in a browser, with the network.
//
// The page follows later compiles by itself. The tab asks for it after each one
// only to say why there is no new page.

import Typography from '@mui/material/Typography';
import { useTheme } from '@mui/material/styles';
import { useEffect, useRef, useState } from 'react';
import { ARTICLE_SANDBOX } from '../lib/article';
import { openArticle } from '../lib/article.tauri';
import type { ProjectFile } from '../lib/projectFile';
import { needsTexFiles } from '../lib/texFiles';

interface ArticleViewProps {
  /** The main file whose pdf shows; null without one. */
  source: ProjectFile | null;
  /** The path of that pdf, which each compile that succeeds changes. */
  pdfPath: string | null;
}

/** The page's address, and why there is no newer one. */
type Page = { src?: string; error?: string };

async function openPage(source: ProjectFile): Promise<Page> {
  try {
    const missing = await needsTexFiles();
    return missing ? { error: missing } : { src: await openArticle(source) };
  } catch (e) {
    return { error: String(e) };
  }
}

export default function ArticleView({ source, pdfPath }: ArticleViewProps) {
  const { mode } = useTheme().palette;
  const [opened, setOpened] = useState<(Page & { of: ProjectFile }) | null>(null);
  const page = opened?.of === source ? opened : null;
  useEffect(() => {
    if (!source) return;
    let left = false;
    void openPage(source).then((page) => {
      // Without a new page the last one stays.
      if (!left)
        setOpened((last) => ({
          src: last?.of === source ? last.src : undefined,
          ...page,
          of: source,
        }));
    });
    return () => {
      left = true;
    };
  }, [source, pdfPath]);

  // Not the `src` attribute, whose every change is a step for Back to undo.
  // Another fragment tells the page of the mode without loading it again.
  const frame = useRef<HTMLIFrameElement>(null);
  const src = page?.src;
  useEffect(() => {
    if (src) frame.current?.contentWindow?.location.replace(`${src}#m-mode=${mode}`);
  }, [src, mode]);

  const text =
    page?.error ??
    (page ? null : source ? 'Loading article…' : 'No article yet: compile the paper first');
  return (
    <>
      {text ? (
        <Typography color={page ? 'error' : undefined} sx={{ p: 2 }}>
          {text}
        </Typography>
      ) : null}
      {src ? (
        <iframe
          ref={frame}
          title="Article"
          sandbox={ARTICLE_SANDBOX}
          allowFullScreen
          style={{ flex: 1, minHeight: 0, border: 0 }}
        />
      ) : null}
    </>
  );
}
