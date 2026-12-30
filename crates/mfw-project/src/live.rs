//! The live index of a project: built by walking the root,
//! kept current by change batches (the app's watcher) or by a stat walk
//! before each read (a root that cannot be watched), with the clients' unsaved
//! texts laid over it at each read. Lives in memory; nothing is written anywhere.

use crate::fs::is_hidden_name;
use crate::{Project, unsaved};
use typed_path::Utf8UnixPath;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::SystemTime;

use mfw_structure::{Disk, FileView, ProjectIndex, Source};

/// Files larger than this are listed without text.
const MAX_TEXT_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Total text one project may hold; later files are listed without text.
const MAX_PROJECT_TEXT_BYTES: u64 = 256 * 1024 * 1024;
/// Files one project lists; the walk stops there.
const MAX_FILES: usize = 20_000;

/// Size and mtime of a file as last read.
type Stamp = (u64, Option<SystemTime>);

#[derive(Default)]
pub struct Live {
    pub index: ProjectIndex,
    stamps: HashMap<String, Stamp>,
    /// Disk text bytes held per file, summed in `text_bytes`.
    text_len: HashMap<String, u64>,
    text_bytes: u64,
    /// The latest watcher's sign of life. While it lives it reports changes, so
    /// reads skip the stat walk.
    watcher: Weak<()>,
    built: bool,
    /// Files the walk left out at `MAX_FILES`.
    pub truncated: usize,
}

/// The index, locked. After a panic under the lock it may be half changed, so
/// the next read takes every file from disk again.
fn lock(live: &Mutex<Live>) -> MutexGuard<'_, Live> {
    live.lock().unwrap_or_else(|poisoned| {
        live.clear_poison();
        let mut l = poisoned.into_inner();
        l.built = false;
        // No file has this stamp.
        l.stamps.values_mut().for_each(|s| *s = (u64::MAX, None));
        l
    })
}

pub(crate) fn rel_of(root: &Path, abs: &Path) -> Option<String> {
    let rel = crate::fs::rel_to(root, abs).ok()?;
    (!rel.as_str().is_empty()).then(|| rel.into_string())
}

/// True when any segment of `rel` is a name listings hide.
fn hidden(rel: &str) -> bool {
    rel.split('/').any(is_hidden_name)
}

fn stamp_of(meta: &std::fs::Metadata) -> Stamp {
    (meta.len(), meta.modified().ok())
}

impl Live {
    /// Read one file into the index.
    fn load(&mut self, root: &Path, rel: &str, meta: &std::fs::Metadata) {
        // First, so that a file read again counts once against the cap.
        self.forget_bytes(rel);
        let bytes = meta.len();
        let disk = if !mfw_structure::is_text_path(rel)
            || bytes > MAX_TEXT_FILE_BYTES
            || self.text_bytes + bytes > MAX_PROJECT_TEXT_BYTES
        {
            Disk::Listed(bytes)
        } else {
            match std::fs::read(root.join(rel)) {
                Ok(b) => String::from_utf8(b).map_or(Disk::Listed(bytes), Disk::Text),
                Err(_) => return self.forget(rel),
            }
        };
        if let Disk::Text(t) = &disk {
            self.text_bytes += t.len() as u64;
            self.text_len.insert(rel.to_string(), t.len() as u64);
        }
        self.stamps.insert(rel.to_string(), stamp_of(meta));
        self.index.set_disk(rel, disk);
    }

    fn forget_bytes(&mut self, rel: &str) {
        if let Some(n) = self.text_len.remove(rel) {
            self.text_bytes -= n;
        }
    }

    fn forget(&mut self, rel: &str) {
        self.forget_bytes(rel);
        self.stamps.remove(rel);
        self.index.remove(rel);
    }

    /// Walk the whole root: read new and changed files, drop vanished ones.
    fn walk(&mut self, root: &Path) {
        let mut seen: HashSet<String> = HashSet::new();
        let mut dirs = vec![root.to_path_buf()];
        let mut truncated = 0usize;
        while let Some(dir) = dirs.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<_> = rd.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                let name = e.file_name();
                if is_hidden_name(&name.to_string_lossy()) {
                    continue;
                }
                // Symlinks are skipped: nothing outside the root is indexed.
                let Ok(ft) = e.file_type() else { continue };
                if ft.is_dir() {
                    dirs.push(e.path());
                    continue;
                }
                if !ft.is_file() {
                    continue;
                }
                let Some(rel) = rel_of(root, &e.path()) else {
                    continue;
                };
                if seen.len() >= MAX_FILES {
                    truncated += 1;
                    continue;
                }
                let Ok(meta) = e.metadata() else { continue };
                if self.stamps.get(&rel) != Some(&stamp_of(&meta)) {
                    self.load(root, &rel, &meta);
                }
                seen.insert(rel);
            }
        }
        let gone: Vec<String> = self
            .stamps
            .keys()
            .filter(|k| !seen.contains(*k))
            .cloned()
            .collect();
        for rel in gone {
            self.forget(&rel);
        }
        self.truncated = truncated;
        self.built = true;
    }

    /// Re-read the given root-relative paths. A file is read whatever its stamp,
    /// as two quick writes can leave the same one; a directory has the whole root
    /// walked. A file is held at its own path only: one reached through a link is
    /// read there, and one outside the root is not read.
    fn touch(&mut self, root: &Path, rels: &[String]) {
        let mut folders = false;
        for rel in rels {
            if rel.is_empty() || hidden(rel) {
                continue;
            }
            let real = crate::fs::inside(root, Path::new(rel))
                .ok()
                .and_then(|abs| rel_of(root, &abs));
            if real.as_ref() != Some(rel) {
                self.forget_tree(rel);
            }
            let Some(real) = real.filter(|r| !hidden(r)) else {
                continue;
            };
            match std::fs::symlink_metadata(root.join(&real)) {
                Ok(m) if m.is_file() => self.load(root, &real, &m),
                Ok(m) if m.is_dir() => folders = true,
                _ => self.forget_tree(&real),
            }
        }
        // Last: the walk goes by stamps, and the files above are read by now.
        if folders {
            self.walk(root);
        }
    }

    /// Drop `rel` and every file under it.
    fn forget_tree(&mut self, rel: &str) {
        self.forget(rel);
        let under = format!("{rel}/");
        let gone: Vec<String> = self
            .stamps
            .keys()
            .filter(|k| k.starts_with(&under))
            .cloned()
            .collect();
        for k in gone {
            self.forget(&k);
        }
    }

    /// Lay the unsaved texts over the project's files as they are now.
    fn lay_unsaved(&mut self, p: &Project) {
        let texts = unsaved::shown(p);
        let laid = self.index.iter().filter(|f| f.source == Source::Buffer);
        let lifted = laid.filter(|f| !texts.contains_key(f.rel));
        for rel in lifted.map(|f| f.rel.to_owned()).collect::<Vec<_>>() {
            self.index.set_overlay(&rel, None);
        }
        for (rel, text) in texts {
            self.index.set_overlay(&rel, Some(text.to_string()));
        }
    }
}

/// The index with the unsaved texts laid over it, walked first when `is_old` says
/// so, or when it was never built. Every read of an index goes through here.
fn read(p: &Project, is_old: impl FnOnce(&Live) -> bool) -> MutexGuard<'_, Live> {
    let mut l = lock(&p.live);
    if !l.built || is_old(&l) {
        l.walk(&p.root);
    }
    l.lay_unsaved(p);
    l
}

/// Run `f` on the project's index, current as of now: stat-walked first unless a
/// watcher keeps it current.
pub fn with<T>(p: &Project, f: impl FnOnce(&Live) -> T) -> T {
    f(&read(p, |l| l.watcher.strong_count() == 0))
}

/// Run `f` on the project's index with no walk: it has what the session wrote and
/// what a watcher told.
pub(crate) fn held<T>(p: &Project, f: impl FnOnce(&Live) -> T) -> T {
    f(&read(p, |_| false))
}

/// The text of `rel` as indexed, and the file's view.
pub(crate) fn indexed_text<'a>(
    l: &'a Live,
    rel: &Utf8UnixPath,
) -> Result<(&'a str, FileView<'a>), String> {
    let f = l
        .index
        .get(rel.as_str())
        .ok_or_else(|| format!("not an indexed file: {rel}"))?;
    let text = f.text.ok_or_else(|| format!("no text for {rel}"))?;
    Ok((text, f))
}

/// A watcher reports the project's changes from now on, for as long as `alive`
/// lives. The next read walks the root: what was read before may be out of date.
pub(crate) fn watched_by(p: &Project, alive: &Arc<()>) {
    let mut l = lock(&p.live);
    l.watcher = Arc::downgrade(alive);
    l.built = false;
}

/// Have the next read walk the root: changes to it were missed, or not told yet.
pub fn walk_again(p: &Project) {
    lock(&p.live).built = false;
}

/// Apply a batch of changed paths (absolute or root-relative). An index not
/// built yet reads them when it is.
pub(crate) fn touch<S: AsRef<str>>(p: &Project, paths: &[S]) {
    let rels: Vec<String> = paths
        .iter()
        .filter_map(|path| {
            let path = Path::new(path.as_ref());
            if path.is_absolute() {
                rel_of(&p.root, path)
            } else {
                Some(path.to_string_lossy().into_owned())
            }
        })
        .collect();
    let mut l = lock(&p.live);
    if l.built {
        l.touch(&p.root, &rels);
    }
}
