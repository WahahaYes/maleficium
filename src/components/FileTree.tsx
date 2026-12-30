// FileTree.tsx — the project's files. A click opens a file, a double-click makes
// a .tex file the main one, and the menu of a row has the rest.

import { useState } from 'react';
import {
  Box,
  Button,
  Chip,
  List,
  ListItemButton,
  ListItemIcon,
  Menu,
  MenuItem,
  Typography,
} from '@mui/material';
import AddIcon from '@mui/icons-material/Add';
import DescriptionIcon from '@mui/icons-material/Description';
import FolderIcon from '@mui/icons-material/Folder';
import FolderOpenIcon from '@mui/icons-material/FolderOpen';
import { useWorkspace } from '../hooks/useWorkspace';
import { deleteFile, openFile, toggleFolder } from '../lib/files';
import type { FileEntry } from '../lib/generated/api';
import { inFolder, type ProjectFile } from '../lib/projectFile';
import type { Tree } from '../lib/workspace';

/** The rows shown at first, and added by each Show more. */
const ROW_PAGE = 200;

interface Row extends FileEntry {
  file: ProjectFile;
  depth: number;
}

/** The rows of the folder `dir`, each open folder followed by its own. */
function rowsOf(tree: Tree, dir: ProjectFile, depth = 0): Row[] {
  return (tree.listed.get(dir) ?? []).flatMap((entry) => {
    const file = inFolder(dir, entry.name);
    const inside = tree.open.has(file) ? rowsOf(tree, file, depth + 1) : [];
    return [{ ...entry, file, depth }, ...inside];
  });
}

export default function FileTree({
  root,
  mainFile,
  onSetMain,
  onCompileFile,
  onName,
}: {
  /** The project's own folder. */
  root: ProjectFile;
  mainFile: ProjectFile | null;
  onSetMain: (file: ProjectFile) => void;
  onCompileFile: (file: ProjectFile) => void;
  /** Ask for the name of a new file in the folder `at`, or a new name of the file `at`. */
  onName: (does: 'create' | 'rename', at: ProjectFile) => void;
}) {
  const tree = useWorkspace((s) => s.tree);
  const selected = useWorkspace((s) => s.active?.path);
  const [limit, setLimit] = useState(ROW_PAGE);
  // The row whose menu shows. A closed one keeps its row while it fades.
  const [menu, setMenu] = useState<{ row: Row; left: number; top: number; open: boolean }>();
  const rows = rowsOf(tree, root);

  const item = (label: string, run: (file: ProjectFile) => unknown) => (
    <MenuItem
      key={label}
      onClick={() => {
        if (!menu) return;
        setMenu({ ...menu, open: false });
        void run(menu.row.file);
      }}
    >
      {label}
    </MenuItem>
  );
  const isTex = menu?.row.file.endsWith('.tex');
  return (
    <>
      <Box
        onKeyDown={(e) => {
          const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
          if (!step) return;
          e.preventDefault();
          const shown = [...e.currentTarget.querySelectorAll<HTMLElement>('[data-path]')];
          shown[shown.indexOf(e.target as HTMLElement) + step]?.focus();
        }}
      >
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.5, px: 1, pb: 0.5 }}>
          <Typography variant="caption" color="text.secondary" sx={{ flex: 1 }}>
            Files
          </Typography>
          <Button
            size="small"
            aria-label="New file in project root"
            onClick={() => onName('create', root)}
            sx={{ minWidth: 0, px: 1 }}
          >
            <AddIcon fontSize="small" />
          </Button>
        </Box>
        <List dense>
          {rows.slice(0, limit).map((row) => {
            const { file, name, isDir, depth } = row;
            const Icon = !isDir
              ? DescriptionIcon
              : tree.open.has(file)
                ? FolderOpenIcon
                : FolderIcon;
            return (
              <ListItemButton
                key={file}
                data-path={file}
                selected={selected === file}
                onClick={() => (isDir ? toggleFolder(file) : void openFile(file))}
                onDoubleClick={() => {
                  if (file.endsWith('.tex') && !isDir) onSetMain(file);
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  setMenu({ row, left: e.clientX, top: e.clientY, open: true });
                }}
                sx={{ pl: 1 + depth * 2 }}
              >
                <ListItemIcon sx={{ minWidth: 28 }}>
                  <Icon fontSize="small" color="action" />
                </ListItemIcon>
                <Typography variant="body2" noWrap sx={{ flex: 1 }}>
                  {name}
                </Typography>
                {file === mainFile ? (
                  <Chip label="main" size="small" color="primary" sx={{ ml: 1, height: 18 }} />
                ) : null}
              </ListItemButton>
            );
          })}
        </List>
        {rows.length > limit ? (
          <Button size="small" onClick={() => setLimit((l) => l + ROW_PAGE)}>
            Show more ({limit}/{rows.length})
          </Button>
        ) : null}
      </Box>
      {menu ? (
        <Menu
          open={menu.open}
          onClose={() => setMenu({ ...menu, open: false })}
          anchorReference="anchorPosition"
          anchorPosition={menu}
        >
          {menu.row.isDir
            ? item('New file here', (dir) => onName('create', dir))
            : [
                item('Rename', (file) => onName('rename', file)),
                isTex ? item('Set as main', onSetMain) : null,
                isTex ? item('Compile this file', onCompileFile) : null,
                item('Delete', deleteFile),
              ]}
        </Menu>
      ) : null}
    </>
  );
}
