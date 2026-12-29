// FileTree.tsx — project tree: 1-level root, expand-on-demand, CRUD.
//
// Folders load on expand, and open ones again when the tree reloads; long
// listings page in 200 rows at a time ("show more"). Build artifacts, .git and
// the trash are hidden.

import { useEffect, useRef, useState } from 'react';
import {
  Box,
  Button,
  Chip,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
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
import type { TreeEntry } from '../lib/files';
import type { ProjectFile } from '../lib/projectFile';
import { FieldDialog } from './SimpleDialogs';

export interface FileTreeProps {
  tree: TreeEntry[];
  selected: ProjectFile | null;
  onSelect: (path: ProjectFile) => void;
  onDoubleClick?: (path: ProjectFile) => void;
  onDelete?: (path: ProjectFile) => void;
  onSetMain?: (path: ProjectFile) => void;
  onCompileFile?: (path: ProjectFile) => void;
  onCreate?: (dirPath: ProjectFile, name: string) => void;
  onRename?: (path: ProjectFile, newName: string) => void;
  onExpandDir?: (dirPath: ProjectFile, asked: boolean) => Promise<TreeEntry[]>;
  /** The paths of the open folders. */
  openDirs: ReadonlySet<ProjectFile>;
  onOpenDirs: (paths: ReadonlySet<ProjectFile>) => void;
  /** The project's own folder (enables root-level New). */
  rootDir?: ProjectFile | null;
  mainFile?: ProjectFile | null;
}

const ROW_PAGE = 200;

function FileNode({
  node,
  depth,
  selected,
  onSelect,
  onDoubleClick,
  onDelete,
  onSetMain,
  onCompileFile,
  onCreate,
  onRename,
  onExpandDir,
  openDirs,
  setOpen,
  mainFile,
}: {
  node: TreeEntry;
  depth: number;
  selected: ProjectFile | null;
  onSelect: (path: ProjectFile) => void;
  onDoubleClick?: (path: ProjectFile) => void;
  onDelete?: (path: ProjectFile) => void;
  onSetMain?: (path: ProjectFile) => void;
  onCompileFile?: (path: ProjectFile) => void;
  onCreate?: (dirPath: ProjectFile, name: string) => void;
  onRename?: (path: ProjectFile, newName: string) => void;
  onExpandDir?: (dirPath: ProjectFile, asked: boolean) => Promise<TreeEntry[]>;
  openDirs: ReadonlySet<ProjectFile>;
  setOpen: (dir: ProjectFile, open: boolean) => void;
  mainFile?: ProjectFile | null;
}) {
  const open = openDirs.has(node.path);
  const [children, setChildren] = useState<TreeEntry[] | null>(null);
  // Set by a click that opens the folder, until its listing starts.
  const asked = useRef(false);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [naming, setNaming] = useState(false);

  // Each listing of the folder around it makes a new `node`, so an open folder
  // is listed again after every change.
  useEffect(() => {
    if (!open || !onExpandDir) return;
    let stale = false;
    const listing = onExpandDir(node.path, asked.current);
    asked.current = false;
    void listing.then((kids) => {
      if (!stale) setChildren(kids);
    });
    return () => {
      stale = true;
    };
  }, [open, node, onExpandDir]);

  if (node.type === 'file') {
    const isMain = mainFile != null && node.path === mainFile;
    return (
      <>
        <ListItemButton
          data-path={node.path}
          selected={selected === node.path}
          onClick={() => onSelect(node.path)}
          onDoubleClick={() => onDoubleClick?.(node.path)}
          onContextMenu={(e) => {
            e.preventDefault();
            setMenu({ x: e.clientX, y: e.clientY });
          }}
          sx={{ pl: 1 + depth * 2 }}
        >
          <ListItemIcon sx={{ minWidth: 28 }}>
            <DescriptionIcon fontSize="small" color="action" />
          </ListItemIcon>
          <Typography variant="body2" noWrap sx={{ flex: 1 }}>
            {node.name}
          </Typography>
          {isMain ? (
            <Chip label="main" size="small" color="primary" sx={{ ml: 1, height: 18 }} />
          ) : null}
        </ListItemButton>
        <Menu
          open={menu != null}
          onClose={() => setMenu(null)}
          anchorReference="anchorPosition"
          anchorPosition={menu ? { top: menu.y, left: menu.x } : undefined}
        >
          {onRename ? (
            <MenuItem
              onClick={() => {
                setMenu(null);
                setNaming(true);
              }}
            >
              Rename
            </MenuItem>
          ) : null}
          {onSetMain && node.path.endsWith('.tex') ? (
            <MenuItem
              onClick={() => {
                setMenu(null);
                onSetMain(node.path);
              }}
            >
              Set as main
            </MenuItem>
          ) : null}
          {onCompileFile && node.path.endsWith('.tex') ? (
            <MenuItem
              onClick={() => {
                setMenu(null);
                onCompileFile(node.path);
              }}
            >
              Compile this file
            </MenuItem>
          ) : null}
          {onDelete ? (
            <MenuItem
              onClick={() => {
                setMenu(null);
                setConfirmDelete(true);
              }}
            >
              Delete
            </MenuItem>
          ) : null}
        </Menu>
        <FieldDialog
          open={naming}
          title={`Rename ${node.name}`}
          label="New file name"
          initial={() => node.name}
          action="Rename"
          onClose={() => setNaming(false)}
          onSubmit={(name) => onRename?.(node.path, name)}
        />
        <Dialog open={confirmDelete} onClose={() => setConfirmDelete(false)} maxWidth="xs">
          <DialogTitle>Delete {node.name}?</DialogTitle>
          <DialogContent>
            <Typography variant="body2">Moves to trash — Undo restores it.</Typography>
          </DialogContent>
          <DialogActions>
            <Button onClick={() => setConfirmDelete(false)}>Cancel</Button>
            <Button
              variant="contained"
              color="error"
              onClick={() => {
                setConfirmDelete(false);
                onDelete?.(node.path);
              }}
            >
              Delete
            </Button>
          </DialogActions>
        </Dialog>
      </>
    );
  }

  return (
    <>
      <ListItemButton
        data-path={node.path}
        onClick={() => {
          asked.current = !open;
          setOpen(node.path, !open);
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          setMenu({ x: e.clientX, y: e.clientY });
        }}
        sx={{ pl: 1 + depth * 2 }}
      >
        <ListItemIcon sx={{ minWidth: 28 }}>
          {open ? (
            <FolderOpenIcon fontSize="small" color="action" />
          ) : (
            <FolderIcon fontSize="small" color="action" />
          )}
        </ListItemIcon>
        <Typography variant="body2" noWrap sx={{ flex: 1 }}>
          {node.name}
        </Typography>
        {open && !children ? <Typography variant="caption">…</Typography> : null}
      </ListItemButton>
      {open &&
        children?.map((child) => (
          <FileNode
            key={child.path}
            node={child}
            depth={depth + 1}
            selected={selected}
            onSelect={onSelect}
            onDoubleClick={onDoubleClick}
            onDelete={onDelete}
            onSetMain={onSetMain}
            onCompileFile={onCompileFile}
            onCreate={onCreate}
            onRename={onRename}
            onExpandDir={onExpandDir}
            openDirs={openDirs}
            setOpen={setOpen}
            mainFile={mainFile}
          />
        ))}
      <Menu
        open={menu != null && node.type === 'dir'}
        onClose={() => setMenu(null)}
        anchorReference="anchorPosition"
        anchorPosition={menu ? { top: menu.y, left: menu.x } : undefined}
      >
        {onCreate ? (
          <MenuItem
            onClick={() => {
              setMenu(null);
              setNaming(true);
            }}
          >
            New file here
          </MenuItem>
        ) : null}
      </Menu>
      <FieldDialog
        open={naming}
        title={`New file in ${node.name}`}
        label="File name"
        placeholder="name.tex"
        initial={() => ''}
        action="Create"
        onClose={() => setNaming(false)}
        onSubmit={(name) => {
          setOpen(node.path, true);
          onCreate?.(node.path, name);
        }}
      />
    </>
  );
}

export default function FileTree({
  tree,
  selected,
  onSelect,
  onDoubleClick,
  onDelete,
  onSetMain,
  onCompileFile,
  onCreate,
  onRename,
  onExpandDir,
  openDirs,
  onOpenDirs,
  rootDir,
  mainFile,
}: FileTreeProps) {
  const [limit, setLimit] = useState(ROW_PAGE);
  const [focusIdx, setFocusIdx] = useState(0);
  const [naming, setNaming] = useState(false);
  const rootCreate = onCreate && rootDir ? rootDir : null;

  const rows = tree.slice(0, limit);
  const setOpen = (dir: ProjectFile, open: boolean) => {
    const next = new Set(openDirs);
    if (open) next.add(dir);
    else next.delete(dir);
    onOpenDirs(next);
  };

  // The files the arrow keys go through: those of the project folder itself.
  const navPaths = rows.filter((n) => n.type === 'file').map((n) => n.path);
  return (
    <Box
      onKeyDown={(e) => {
        // A row's menu and dialogs send their keys here too, from outside the tree's element.
        if (navPaths.length === 0 || !e.currentTarget.contains(e.target as Node)) return;
        if (e.key === 'ArrowDown') {
          e.preventDefault();
          const n = Math.min(focusIdx + 1, navPaths.length - 1);
          setFocusIdx(n);
          document.querySelector<HTMLElement>(`[data-path="${CSS.escape(navPaths[n])}"]`)?.focus();
        } else if (e.key === 'ArrowUp') {
          e.preventDefault();
          const n = Math.max(focusIdx - 1, 0);
          setFocusIdx(n);
          document.querySelector<HTMLElement>(`[data-path="${CSS.escape(navPaths[n])}"]`)?.focus();
        }
      }}
    >
      <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.5, px: 1, pb: 0.5 }}>
        <Typography variant="caption" color="text.secondary" sx={{ flex: 1 }}>
          Files
        </Typography>
        {rootCreate ? (
          <Button
            size="small"
            aria-label="New file in project root"
            onClick={() => setNaming(true)}
            sx={{ minWidth: 0, px: 1 }}
          >
            <AddIcon fontSize="small" />
          </Button>
        ) : null}
      </Box>
      <List dense>
        {rows.map((node) => (
          <FileNode
            key={node.path}
            node={node}
            depth={0}
            selected={selected}
            onSelect={onSelect}
            onDoubleClick={onDoubleClick}
            onDelete={onDelete}
            onSetMain={onSetMain}
            onCompileFile={onCompileFile}
            onCreate={onCreate}
            onRename={onRename}
            onExpandDir={onExpandDir}
            openDirs={openDirs}
            setOpen={setOpen}
            mainFile={mainFile}
          />
        ))}
      </List>
      {rootCreate ? (
        <FieldDialog
          open={naming}
          title="New file in project"
          label="File name"
          placeholder="name.tex"
          initial={() => ''}
          action="Create"
          onClose={() => setNaming(false)}
          onSubmit={(name) => onCreate?.(rootCreate, name)}
        />
      ) : null}
      {tree.length > limit ? (
        <Button size="small" onClick={() => setLimit((l) => l + ROW_PAGE)}>
          Show more ({limit}/{tree.length})
        </Button>
      ) : null}
    </Box>
  );
}
