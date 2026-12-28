// FileTree.tsx — project tree: 1-level root, expand-on-demand, search, CRUD.
//
// Folders load on expand, and open ones again when the tree reloads; long
// listings page in 200 rows at a time ("show more"). Build artifacts, .git and
// the trash are hidden. A filter cuts the tree down to the files of the whole
// project whose name contains it, inside their folders.

import { useEffect, useMemo, useRef, useState } from 'react';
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
  TextField,
  Typography,
} from '@mui/material';
import AddIcon from '@mui/icons-material/Add';
import SearchIcon from '@mui/icons-material/Search';
import DescriptionIcon from '@mui/icons-material/Description';
import FolderIcon from '@mui/icons-material/Folder';
import FolderOpenIcon from '@mui/icons-material/FolderOpen';
import { matchNames, TreeEntry, treeOf } from '../lib/files';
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
  /** The files the project index knows, root-relative, for the filter. */
  listFiles: () => Promise<string[]>;
  /** The paths of the open folders. */
  openDirs: ReadonlySet<ProjectFile>;
  onOpenDirs: (paths: ReadonlySet<ProjectFile>) => void;
  /** The project's own folder (enables root-level New when tree is empty/filtered). */
  rootDir?: ProjectFile | null;
  mainFile?: ProjectFile | null;
}

const ROW_PAGE = 200;

/** `paths` with `path` in it, or without it. */
function toggled(
  paths: ReadonlySet<ProjectFile>,
  path: ProjectFile,
  on: boolean,
): ReadonlySet<ProjectFile> {
  const next = new Set(paths);
  if (on) next.add(path);
  else next.delete(path);
  return next;
}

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
  isOpen,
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
  isOpen: (dir: TreeEntry) => boolean;
  setOpen: (dir: TreeEntry, open: boolean) => void;
  mainFile?: ProjectFile | null;
}) {
  const open = isOpen(node);
  const [listed, setListed] = useState<TreeEntry[] | null>(null);
  const children = node.children ?? listed;
  // Set by a click that opens the folder, until its listing starts.
  const asked = useRef(false);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [naming, setNaming] = useState(false);

  // Each listing of the folder around it makes a new `node`, so an open folder
  // is listed again after every change.
  useEffect(() => {
    if (!open || node.children || !onExpandDir) return;
    let stale = false;
    const listing = onExpandDir(node.path, asked.current);
    asked.current = false;
    void listing.then((kids) => {
      if (!stale) setListed(kids);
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
          setOpen(node, !open);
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
            isOpen={isOpen}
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
          setOpen(node, true);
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
  listFiles,
  openDirs,
  onOpenDirs,
  rootDir,
  mainFile,
}: FileTreeProps) {
  const [limit, setLimit] = useState(ROW_PAGE);
  const [focusIdx, setFocusIdx] = useState(0);
  const [query, setQuery] = useState('');
  const [naming, setNaming] = useState(false);
  const rootCreate = onCreate && rootDir ? rootDir : null;

  // Each reload makes a new `tree`: the project's files may be others too.
  const filtering = query.trim() !== '';
  const [files, setFiles] = useState<string[] | null>(null);
  useEffect(() => {
    if (!filtering) return;
    let stale = false;
    void listFiles().then((all) => {
      if (!stale) setFiles(all);
    });
    return () => {
      stale = true;
    };
  }, [filtering, tree, listFiles]);

  // The files that match, or null for the whole tree.
  const matches = useMemo(
    () => (filtering && files ? matchNames(files, query) : null),
    [filtering, files, query],
  );
  const total = (matches ?? tree).length;
  const rows = useMemo(
    () => (matches && rootDir ? treeOf(rootDir, matches.slice(0, limit)) : tree.slice(0, limit)),
    [matches, tree, limit, rootDir],
  );

  // A filtered tree opens every folder; those closed in it are closed there alone.
  const [shut, setShut] = useState<ReadonlySet<ProjectFile>>(new Set());
  const isOpen = (dir: TreeEntry) => (dir.children ? !shut.has(dir.path) : openDirs.has(dir.path));
  const setOpen = (dir: TreeEntry, open: boolean) => {
    if (dir.children) setShut(toggled(shut, dir.path, !open));
    else onOpenDirs(toggled(openDirs, dir.path, open));
  };

  // The files the arrow keys go through: those of the project folder itself,
  // or all that a filtered tree shows.
  const filePaths = (entries: TreeEntry[]): ProjectFile[] =>
    entries.flatMap((n) => {
      if (n.type === 'file') return [n.path];
      return n.children && isOpen(n) ? filePaths(n.children) : [];
    });
  const navPaths = filePaths(rows);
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
        <SearchIcon fontSize="small" color="action" />
        <TextField
          size="small"
          fullWidth
          placeholder="Filter files"
          aria-label="Filter files"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setShut(new Set());
          }}
          onKeyDown={(e) => {
            if (e.key !== 'Enter' || !matches || navPaths.length === 0) return;
            e.preventDefault();
            onSelect(navPaths[0]);
          }}
        />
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
            isOpen={isOpen}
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
      {total > limit ? (
        <Button size="small" onClick={() => setLimit((l) => l + ROW_PAGE)}>
          Show more ({limit}/{total})
        </Button>
      ) : null}
    </Box>
  );
}
