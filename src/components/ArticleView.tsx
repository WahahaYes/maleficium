// ArticleView.tsx — the Article tab body.
//
// The page Preview in Browser shows, without its PDF link, in a sandboxed
// frame (ARTICLE_SANDBOX; lib/article.ts says why it cannot call the app). The
// frame loads the page from its own URL (the app's shelf, via the
// `maleficium-article` scheme), never as srcdoc: a srcdoc inherits the window's
// CSP, which refuses the reader's inline script, so nothing would mount. From
// its URL the page and its widgets run as they do in a browser, with the
// network.
// Editor-to-article sync is forward-only: the caret's anchor posts into the
// frame and the bytes scroll to it; the article reports nothing back.

import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Typography from '@mui/material/Typography';
import { useEffect, useRef } from 'react';
import { ARTICLE_SANDBOX, articleModeMessage, articleScrollMessage } from '../lib/article';

export interface ArticleViewProps {
  /** The reader page's URL, or null before the first load. */
  src: string | null;
  loading: boolean;
  error: string | null;
  /** False with no compiled output to read (nothing to load yet). */
  canLoad: boolean;
  /** True while a compile runs (the page would describe the old document). */
  compiling: boolean;
  zoomPercent: number;
  onLoad: () => void;
  /** The caret section's anchor, or null when the caret names none. */
  anchorId: string | null;
  /** The colour mode the article shows (the frame's own toggle hides). */
  mode: 'light' | 'dark';
}

export default function ArticleView({
  src,
  loading,
  error,
  canLoad,
  compiling,
  zoomPercent,
  onLoad,
  anchorId,
  mode,
}: ArticleViewProps) {
  const frameRef = useRef<HTMLIFrameElement>(null);

  // Forward-only sync: post the caret's anchor into the frame, where the
  // page scrolls to it. The post repeats twice, and the frame's load posts
  // again: a fresh page may not have its listener yet. The article never
  // replies.
  useEffect(() => {
    if (!src || !anchorId) return;
    const msg = articleScrollMessage(anchorId);
    const post = () => frameRef.current?.contentWindow?.postMessage(msg, '*');
    post();
    const t = setInterval(post, 250);
    const stop = setTimeout(() => clearInterval(t), 500);
    return () => {
      clearInterval(t);
      clearTimeout(stop);
    };
  }, [src, anchorId]);

  // The app sets the article's colour mode; like the scroll, the post
  // repeats briefly (and again on load) so a fresh page hears it.
  useEffect(() => {
    if (!src) return;
    const msg = articleModeMessage(mode);
    const post = () => frameRef.current?.contentWindow?.postMessage(msg, '*');
    post();
    const t = setInterval(post, 250);
    const stop = setTimeout(() => clearInterval(t), 1000);
    return () => {
      clearInterval(t);
      clearTimeout(stop);
    };
  }, [src, mode]);

  // Once the page has loaded its listener is there: post the current mode
  // and caret anchor, whatever the repeats above missed.
  const onFrameLoad = () => {
    const win = frameRef.current?.contentWindow;
    if (!win) return;
    win.postMessage(articleModeMessage(mode), '*');
    if (anchorId) win.postMessage(articleScrollMessage(anchorId), '*');
  };

  let body: React.ReactNode = null;
  if (loading) body = <Typography variant="body1">Loading article…</Typography>;
  if (!body && error)
    body = (
      <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1, p: 2 }}>
        <Typography variant="body1" color="error">
          {error}
        </Typography>
        <Box>
          <Button size="small" onClick={onLoad} disabled={compiling}>
            Try again
          </Button>
        </Box>
      </Box>
    );

  if (!body && !src) {
    if (compiling) body = <Typography variant="body1">Compiling…</Typography>;
    else if (!canLoad)
      body = <Typography variant="body1">No article yet — compile the paper first</Typography>;
    else
      body = (
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1, p: 2 }}>
          <Typography variant="body1">The article is not loaded</Typography>
          <Box>
            <Button size="small" onClick={onLoad}>
              Load article
            </Button>
          </Box>
        </Box>
      );
  }

  if (!body && src) {
    body = (
      <Box sx={{ flex: 1, minHeight: 0, display: 'flex' }}>
        <iframe
          ref={frameRef}
          title="Article"
          sandbox={ARTICLE_SANDBOX}
          allowFullScreen
          referrerPolicy="no-referrer"
          src={src}
          onLoad={onFrameLoad}
          style={
            {
              width: '100%',
              height: '100%',
              border: 0,
              backgroundColor: 'transparent',
              zoom: zoomPercent / 100,
            } as React.CSSProperties
          }
        />
      </Box>
    );
  }

  return <Box sx={{ flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column' }}>{body}</Box>;
}
