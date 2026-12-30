import type { ComponentProps } from 'react';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import ButtonBase from '@mui/material/ButtonBase';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import { baseName } from '../lib/paths';
import FileTree from './FileTree';
import OutlineView from './OutlineView';
import SearchPanel from './SearchPanel';

// The left column: project search while it is open, otherwise the file tree
// over the outline; with no project open, the three ways to start one and
// the recent projects.
export default function SideColumn({
  searchOpen,
  search,
  tree,
  outlineVisible,
  outline,
  width,
  onOpenProject,
  onNewFromTemplate,
  onWelcome,
  recents,
  onOpenRecent,
}: {
  searchOpen: boolean;
  search: ComponentProps<typeof SearchPanel>;
  /** Null when no project is open. */
  tree: ComponentProps<typeof FileTree> | null;
  outlineVisible: boolean;
  outline: ComponentProps<typeof OutlineView>;
  width: number;
  onOpenProject: () => void;
  onNewFromTemplate: () => void;
  onWelcome: () => void;
  recents: string[];
  onOpenRecent: (root: string) => void;
}) {
  return (
    <Box
      sx={{
        width,
        flexShrink: 0,
        overflow: 'auto',
        p: 1,
        display: 'flex',
        flexDirection: 'column',
      }}
    >
      {tree && searchOpen ? (
        <SearchPanel {...search} />
      ) : tree ? (
        <>
          <Box sx={{ flexShrink: 0 }}>
            <FileTree key={tree.root} {...tree} />
          </Box>
          {outlineVisible ? <OutlineView {...outline} /> : null}
        </>
      ) : (
        <Box sx={{ display: 'flex', flexDirection: 'column', gap: 1, minWidth: 0 }}>
          <Typography variant="body2" color="text.secondary">
            Open a project to browse files.
          </Typography>
          <Button size="small" variant="contained" fullWidth onClick={onOpenProject}>
            Open Project…
          </Button>
          <Button size="small" variant="outlined" fullWidth onClick={onNewFromTemplate}>
            New Project from Template…
          </Button>
          <Button size="small" variant="outlined" fullWidth onClick={onWelcome}>
            Open the Welcome Project
          </Button>
          {recents.length > 0 ? (
            <>
              <Typography variant="caption" color="text.secondary">
                Recent
              </Typography>
              <Box sx={{ display: 'flex', flexDirection: 'column', minWidth: 0 }}>
                {recents.map((r) => (
                  <Tooltip key={r} title={r} placement="right">
                    <ButtonBase
                      onClick={() => onOpenRecent(r)}
                      sx={{
                        justifyContent: 'flex-start',
                        px: 1,
                        py: 0.5,
                        borderRadius: 1,
                        minWidth: 0,
                      }}
                    >
                      <Typography variant="body2" noWrap>
                        {baseName(r) || r}
                      </Typography>
                    </ButtonBase>
                  </Tooltip>
                ))}
              </Box>
            </>
          ) : null}
        </Box>
      )}
    </Box>
  );
}
