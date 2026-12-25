// The preview column: PDF and Article tabs sharing one pane. The tab row ends
// with the icon button that hides the column; the article's toolbar is in it
// where the pane is wide enough, else below it.
//
// The PDF tab is the SyncTeX bitmap view. The Article tab renders the last
// compile's reader bundle in a sandboxed frame. Sync is
// forward-only: the caret's section posts its anchor into the frame and the
// bytes scroll there; the article never reports back. While it is
// open, the Article tab loads once for each new pdf. It also reloads by hand,
// except during a compile.
// The article has no pages, so only zoom carries over.

import type { ComponentProps } from 'react';
import { useEffect, useState } from 'react';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Tooltip from '@mui/material/Tooltip';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import ZoomInIcon from '@mui/icons-material/ZoomIn';
import ZoomOutIcon from '@mui/icons-material/ZoomOut';
import RefreshIcon from '@mui/icons-material/Refresh';
import ChevronRightIcon from '@mui/icons-material/ChevronRight';
import Preview from './Preview';
import ArticleView from './ArticleView';
import {
  articleZoomLabel,
  loadArticleMode,
  resolveArticleMode,
  saveArticleMode,
  shouldLoadArticle,
  stepArticleZoom,
  type ArticleMode,
} from '../lib/article';
import { useTheme } from '@mui/material/styles';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import BrightnessAutoIcon from '@mui/icons-material/BrightnessAuto';
import LightModeIcon from '@mui/icons-material/LightMode';
import DarkModeIcon from '@mui/icons-material/DarkMode';
import { workspace } from '../lib/workspace';

type PreviewTab = 'pdf' | 'article';

export interface ArticlePaneProps {
  src: string | null;
  loading: boolean;
  error: string | null;
  /** The preview's stamp when a load last began, whatever came of it. */
  triedStamp: string | null;
  /** False with no compiled output to read. */
  canLoad: boolean;
  onLoad: () => void;
  /** The caret section's anchor, scrolled to inside the article frame. */
  anchor: string | null;
}

export interface PreviewPaneProps extends Omit<ComponentProps<typeof Preview>, 'onZoom'> {
  /** Each project starts with a fresh PDF view. */
  projectId: string | null;
  /** True while a compile runs (article reload stays off). */
  compiling?: boolean;
  article: ArticlePaneProps;
  /** Collapses the preview column. */
  onHide: () => void;
}

/** Narrower, the tabs give up their padding. Both limits hold at 150% scale. */
const NARROW = '@container (max-width: 250px)';
/** The tabs, the article's toolbar and the hide button fit in one row. */
const WIDE = '@container (min-width: 740px)';
const TAB_SX = { minHeight: 36, py: 0.5, [NARROW]: { minWidth: 0, px: 0.5 } };

export default function PreviewPane({
  projectId,
  compiling = false,
  article,
  onHide,
  ...pdf
}: PreviewPaneProps) {
  const [tab, setTab] = useState<PreviewTab>('pdf');
  const [articleZoom, setArticleZoom] = useState(100);
  const [articleMode, setArticleMode] = useState<ArticleMode>(loadArticleMode);
  const appDark = useTheme().palette.mode === 'dark';

  const { canLoad, triedStamp, loading, onLoad } = article;
  const loads = shouldLoadArticle(
    tab === 'article',
    triedStamp,
    canLoad ? pdf.stamp : null,
    compiling || loading,
  );
  useEffect(() => {
    if (loads) onLoad();
  }, [loads, onLoad]);

  return (
    <Box
      sx={{
        display: 'flex',
        flexDirection: 'column',
        height: '100%',
        minHeight: 0,
        overflow: 'hidden',
      }}
    >
      <Box
        sx={{
          containerType: 'inline-size',
          flexShrink: 0,
          display: 'flex',
          flexWrap: 'wrap',
          alignItems: 'center',
          columnGap: 1,
        }}
      >
        <Tabs
          aria-label="Preview type"
          value={tab}
          onChange={(_, v: PreviewTab) => setTab(v)}
          sx={{ minHeight: 36 }}
        >
          <Tab label="PDF" value="pdf" sx={TAB_SX} />
          <Tab label="Article" value="article" sx={TAB_SX} />
        </Tabs>
        {tab === 'article' ? (
          <Box
            sx={{
              display: 'flex',
              flexWrap: 'wrap',
              alignItems: 'center',
              justifyContent: 'flex-end',
              gap: 0.5,
              order: 1,
              flexBasis: '100%',
              [WIDE]: { order: 0, flexBasis: 'auto', ml: 'auto' },
            }}
          >
            {compiling ? (
              <Typography variant="caption" color="text.secondary">
                Compiling…
              </Typography>
            ) : null}
            <Button
              size="small"
              aria-label="Reload article"
              title={compiling ? 'Unavailable while compiling' : 'Reload article'}
              startIcon={<RefreshIcon fontSize="small" />}
              onClick={article.onLoad}
              disabled={compiling || article.loading || !article.canLoad}
            >
              Reload
            </Button>
            <ToggleButtonGroup
              size="small"
              exclusive
              aria-label="Article colour mode"
              value={articleMode}
              onChange={(_, v: ArticleMode | null) => {
                if (!v) return;
                setArticleMode(v);
                saveArticleMode(v);
              }}
            >
              <ToggleButton value="system" aria-label="Follow the app" title="Follow the app">
                <BrightnessAutoIcon fontSize="small" />
              </ToggleButton>
              <ToggleButton value="light" aria-label="Light" title="Light">
                <LightModeIcon fontSize="small" />
              </ToggleButton>
              <ToggleButton value="dark" aria-label="Dark" title="Dark">
                <DarkModeIcon fontSize="small" />
              </ToggleButton>
            </ToggleButtonGroup>
            <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.5 }}>
              <Button
                size="small"
                aria-label="Zoom article out"
                sx={{ minWidth: 0 }}
                onClick={() => setArticleZoom((z) => stepArticleZoom(z, 'out'))}
              >
                <ZoomOutIcon fontSize="small" />
              </Button>
              <Typography variant="caption" aria-label="Article zoom">
                {articleZoomLabel(articleZoom)}
              </Typography>
              <Button
                size="small"
                aria-label="Zoom article in"
                sx={{ minWidth: 0 }}
                onClick={() => setArticleZoom((z) => stepArticleZoom(z, 'in'))}
              >
                <ZoomInIcon fontSize="small" />
              </Button>
            </Box>
          </Box>
        ) : null}
        <Tooltip title="Hide preview">
          <IconButton
            size="small"
            aria-label="Hide preview"
            onClick={onHide}
            sx={{ ml: 'auto', [WIDE]: { ml: tab === 'article' ? 0 : 'auto' } }}
          >
            <ChevronRightIcon fontSize="small" />
          </IconButton>
        </Tooltip>
      </Box>
      {tab === 'pdf' ? (
        <Preview
          key={projectId}
          {...pdf}
          onZoom={(mode, percent) =>
            workspace.setStatus(
              `preview zoom ${mode.kind === 'percent' ? '' : mode.kind + ' '}${Math.round(percent)}%`,
            )
          }
        />
      ) : (
        <ArticleView
          src={article.src}
          loading={article.loading}
          error={article.error}
          canLoad={article.canLoad}
          compiling={compiling}
          zoomPercent={articleZoom}
          onLoad={article.onLoad}
          anchorId={article.anchor}
          mode={resolveArticleMode(articleMode, appDark)}
        />
      )}
    </Box>
  );
}
