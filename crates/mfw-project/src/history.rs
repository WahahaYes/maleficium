//! App-local revision history: content-addressed blobs plus a per-project
//! index, keyed by `(project, rel)`. Snapshots are taken on save and
//! before any write that replaces a file's content (restore, replace), so
//! the list is always the way back. Nothing is written to the project dir.
//!
//! One store serves the app and the MCP server; an advisory lock on the
//! project's history dir serializes writers across processes.

use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use crate::dirs::{self, write_whole};
use crate::fs::Project;
use crate::mainfile::moved;
use crate::watch::OwnWrites;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

/// Hard cap per file. Oldest revisions are evicted first.
const MAX_REVISIONS_PER_FILE: usize = 50;
/// Soft cap on summed distinct blob bytes for one project.
const MAX_HISTORY_BYTES_PER_PROJECT: u64 = 256 * 1024 * 1024;
/// Byte-cap eviction never takes a file below this many revisions.
const MIN_REVISIONS_KEPT_PER_FILE: usize = 5;
/// Files larger than this are not snapshotted.
pub(crate) const SNAPSHOT_MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Replace batches remembered per project, newest kept.
const MAX_BATCHES: usize = 20;

const UNAVAILABLE: &str = "the revision is not in history";

/// Why history does not hold a file's content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RevisionSkipReason {
    NotText,
    TooLarge,
    Unavailable,
    /// The project's history index exists but cannot be read; it is left
    /// untouched rather than replaced.
    IndexUnreadable,
}

impl RevisionSkipReason {
    /// Why history could not keep what it should have, as the end of a
    /// sentence about the file; none when there was nothing for it to keep.
    pub(crate) fn lost(self) -> Option<String> {
        match self {
            Self::NotText => None,
            Self::TooLarge | Self::Unavailable | Self::IndexUnreadable => Some(in_words(self)),
        }
    }
}

/// One stored revision as clients get it: opaque id, no hash, no path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Revision {
    pub rev: String,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    pub bytes: u64,
}

/// History caps and what one project currently holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RetentionInfo {
    pub max_revisions_per_file: u32,
    pub max_history_bytes_per_project: u64,
    /// Revisions currently held across the project.
    pub revisions: u32,
    /// Summed distinct blob bytes currently held.
    pub bytes: u64,
}

/// One file of a replace batch and the revision holding its prior content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BatchFile {
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
    pub rev: String,
}

/// A file a replace undo did not put back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceSkipped {
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
    pub reason: String,
}

/// What undoing a replace did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceUndone {
    /// The files put back on disk.
    pub restored: Vec<BatchFile>,
    /// The files left as they are.
    pub skipped: Vec<ReplaceSkipped>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Entry {
    rev: String,
    hash: String,
    at: u64,
    bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Batch {
    at: u64,
    files: Vec<BatchFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Index {
    seq: u64,
    files: BTreeMap<String, Vec<Entry>>,
    #[serde(default)]
    batches: BTreeMap<String, Batch>,
}

impl Index {
    fn empty() -> Self {
        Index {
            seq: 0,
            files: BTreeMap::new(),
            batches: BTreeMap::new(),
        }
    }
}

fn hash_bytes(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    d.iter().map(|b| format!("{:02x}", b)).collect()
}

fn distinct_bytes(index: &Index) -> u64 {
    let mut seen: HashMap<&str, u64> = HashMap::new();
    for list in index.files.values() {
        for e in list {
            seen.insert(&e.hash, e.bytes);
        }
    }
    seen.values().sum()
}

fn live_hashes(index: &Index) -> HashSet<String> {
    index
        .files
        .values()
        .flatten()
        .map(|e| e.hash.clone())
        .collect()
}

/// Evict to the caps: per-file first, then project bytes oldest-first across
/// files, never taking a file below the floor.
fn evict(index: &mut Index) {
    for list in index.files.values_mut() {
        if list.len() > MAX_REVISIONS_PER_FILE {
            list.drain(..list.len() - MAX_REVISIONS_PER_FILE);
        }
    }
    while distinct_bytes(index) > MAX_HISTORY_BYTES_PER_PROJECT {
        let oldest = index
            .files
            .iter()
            .filter(|(_, l)| l.len() > MIN_REVISIONS_KEPT_PER_FILE)
            .filter_map(|(rel, l)| l.first().map(|e| (e.at, rel.clone())))
            .min();
        match oldest {
            Some((_, rel)) => {
                index.files.get_mut(&rel).map(|l| l.remove(0));
            }
            None => return,
        }
    }
    while index.batches.len() > MAX_BATCHES {
        let oldest = index
            .batches
            .iter()
            .min_by_key(|(_, b)| b.at)
            .map(|(k, _)| k.clone());
        if let Some(k) = oldest {
            index.batches.remove(&k);
        }
    }
}

/// Why a path cannot be snapshotted, if it cannot.
fn ineligible(rel: &str, len: u64) -> Option<RevisionSkipReason> {
    if !mfw_structure::is_text_path(rel) {
        return Some(RevisionSkipReason::NotText);
    }
    if len > SNAPSHOT_MAX_FILE_BYTES {
        return Some(RevisionSkipReason::TooLarge);
    }
    None
}

/// `reason` in words, as the end of a sentence about a file.
fn in_words(reason: RevisionSkipReason) -> String {
    match reason {
        RevisionSkipReason::NotText => "it is not a text file".to_string(),
        RevisionSkipReason::TooLarge => {
            format!("it is over {} MB", SNAPSHOT_MAX_FILE_BYTES / (1024 * 1024))
        }
        RevisionSkipReason::Unavailable => "the history cannot be written".to_string(),
        RevisionSkipReason::IndexUnreadable => "the history cannot be read".to_string(),
    }
}

/// Refuses content of `len` bytes that history could not keep for `rel`.
pub(crate) fn check_keepable(rel: &str, len: usize) -> Result<(), String> {
    match ineligible(rel, len as u64) {
        Some(r) => Err(format!("{rel} cannot be kept in history: {}", in_words(r))),
        None => Ok(()),
    }
}

/// The refusal to replace a file whose content history could not keep.
fn not_kept(reason: RevisionSkipReason) -> String {
    format!(
        "the file there cannot be kept in history: {}",
        in_words(reason)
    )
}

/// One project's history home.
pub(crate) struct Store {
    dir: PathBuf,
}

impl Store {
    /// The project's store: `<data>/maleficium-history/<id>`.
    pub(crate) fn of(p: &Project) -> Store {
        Store::at(
            p.dirs
                .data()
                .join("maleficium-history")
                .join(p.id.to_string()),
        )
    }

    fn at(dir: PathBuf) -> Store {
        Store { dir }
    }

    fn index_path(&self) -> PathBuf {
        self.dir.join("index.json")
    }

    fn blob_path(&self, hash: &str) -> PathBuf {
        self.dir.join("blobs").join(&hash[..2]).join(hash)
    }

    fn lock(&self) -> Result<std::fs::File, String> {
        dirs::lock(&self.dir.join("lock"))
            .map_err(|e| format!("history unavailable at {}: {e}", self.dir.display()))
    }

    /// Missing means no history yet; anything unreadable is an error, so no
    /// caller replaces history it could not read. A field it does not know is
    /// left out.
    fn read_index(&self) -> Result<Index, String> {
        match std::fs::read_to_string(self.index_path()) {
            Ok(raw) => serde_json::from_str(&raw).map_err(|_| "history index is damaged".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Index::empty()),
            Err(e) => Err(format!("history index unreadable: {}", e)),
        }
    }

    fn write_index(&self, index: &Index) -> Result<(), String> {
        let body = serde_json::to_vec(index).map_err(|e| e.to_string())?;
        write_whole(&self.index_path(), &body)
    }

    /// Delete blobs among `touched` that no revision references any more.
    fn sweep(&self, index: &Index, touched: &HashSet<String>) {
        let live = live_hashes(index);
        for h in touched.difference(&live) {
            // necro-allow rust/swallowed-error: best-effort cleanup; a failure leaves an unreferenced blob that no revision reads
            let _ = std::fs::remove_file(self.blob_path(h));
        }
    }

    /// Add one revision to `index` (blob written if new) and return its id.
    /// `None` when the content equals the file's latest revision.
    fn add(&self, index: &mut Index, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> {
        let hash = hash_bytes(bytes);
        let list = index.files.entry(rel.to_string()).or_default();
        if list.last().is_some_and(|e| e.hash == hash) {
            return Ok(None);
        }
        let blob = self.blob_path(&hash);
        if !blob.exists() {
            let dir = blob.parent().ok_or("blob path has no parent")?;
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            write_whole(&blob, bytes)?;
        }
        index.seq += 1;
        let rev = index.seq.to_string();
        list.push(Entry {
            rev: rev.clone(),
            hash,
            at: crate::now_ms(),
            bytes: bytes.len() as u64,
        });
        Ok(Some(rev))
    }

    /// Evict, persist, and drop blobs the eviction orphaned.
    fn commit(&self, mut index: Index) -> Result<(), String> {
        let before = live_hashes(&index);
        evict(&mut index);
        self.write_index(&index)?;
        self.sweep(&index, &before);
        Ok(())
    }

    /// Makes sure history holds `bytes`, what the file `rel` has, as its latest
    /// revision, or says why it cannot.
    pub(crate) fn keep(&self, rel: &str, bytes: &[u8]) -> Result<(), RevisionSkipReason> {
        if let Some(reason) = ineligible(rel, bytes.len() as u64) {
            return Err(reason);
        }
        let _lock = self.lock().map_err(|_| RevisionSkipReason::Unavailable)?;
        let mut index = self
            .read_index()
            .map_err(|_| RevisionSkipReason::IndexUnreadable)?;
        let added = self.add(&mut index, rel, bytes);
        let kept = added.and_then(|rev| rev.map_or(Ok(()), |_| self.commit(index)));
        kept.map_err(|_| RevisionSkipReason::Unavailable)
    }

    /// Makes sure history holds each file's `current`, as [`Store::keep`] does,
    /// in one write of the index.
    pub(crate) fn keep_all(&self, files: &[(&str, &[u8])]) -> Result<(), String> {
        if files.is_empty() {
            return Ok(());
        }
        let _lock = self.lock()?;
        let mut index = self.read_index()?;
        let mut new = false;
        for (rel, current) in files {
            new |= self.add(&mut index, rel, current)?.is_some();
        }
        if new { self.commit(index) } else { Ok(()) }
    }

    /// The revisions of a renamed file, or of each file in a renamed folder, go by
    /// its new path, after those of a file that had that path before.
    fn follow_rename(&self, old: &Utf8UnixPath, new: &Utf8UnixPath) -> Result<(), String> {
        let moved = |rel: &str| moved(Utf8UnixPath::new(rel), old, new);
        let _lock = self.lock()?;
        let mut index = self.read_index()?;
        let renamed = index.files.extract_if(.., |rel, _| moved(rel).is_some());
        for (rel, list) in renamed.collect::<Vec<_>>() {
            let to = moved(&rel).map_or(rel, Utf8UnixPathBuf::into_string);
            index.files.entry(to).or_default().extend(list);
        }
        for file in index.batches.values_mut().flat_map(|b| &mut b.files) {
            file.rel = moved(file.rel.as_str()).unwrap_or_else(|| file.rel.clone());
        }
        self.write_index(&index)
    }

    /// Snapshot the prior content of every file a replace will change, as one
    /// batch. Refuses the whole batch when any file cannot be snapshotted.
    fn record_batch(&self, files: &[(String, Vec<u8>)]) -> Result<String, String> {
        for (rel, bytes) in files {
            check_keepable(rel, bytes.len())?;
        }
        let _lock = self.lock()?;
        let mut index = self.read_index()?;
        let id = format!("b{}", index.seq + 1);
        let mut members = Vec::new();
        for (rel, bytes) in files {
            let rev = match self.add(&mut index, rel, bytes)? {
                Some(rev) => rev,
                None => index.files[rel]
                    .last()
                    .map(|e| e.rev.clone())
                    .unwrap_or_default(),
            };
            members.push(BatchFile {
                rel: Utf8UnixPathBuf::from(rel.as_str()),
                rev,
            });
        }
        index.batches.insert(
            id.clone(),
            Batch {
                at: crate::now_ms(),
                files: members,
            },
        );
        self.commit(index)?;
        Ok(id)
    }

    /// Revisions of one file, newest first. No readable history lists none.
    pub(crate) fn list(&self, rel: &str) -> Vec<Revision> {
        let Ok(index) = self.read_index() else {
            return Vec::new();
        };
        index
            .files
            .get(rel)
            .map(|l| {
                l.iter()
                    .rev()
                    .map(|e| Revision {
                        rev: e.rev.clone(),
                        at: e.at,
                        bytes: e.bytes,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Exact bytes of one revision, if it and its blob are readable.
    pub fn get(&self, rel: &str, rev: &str) -> Option<Vec<u8>> {
        self.get_in(&self.read_index().ok()?, rel, rev)
    }

    fn get_in(&self, index: &Index, rel: &str, rev: &str) -> Option<Vec<u8>> {
        let e = index.files.get(rel)?.iter().find(|e| e.rev == rev)?;
        std::fs::read(self.blob_path(&e.hash)).ok()
    }

    fn retention(&self) -> RetentionInfo {
        let (revisions, bytes) = match self.read_index() {
            Ok(i) => (
                // A display count: saturates.
                u32::try_from(i.files.values().map(Vec::len).sum::<usize>()).unwrap_or(u32::MAX),
                distinct_bytes(&i),
            ),
            Err(_) => (0, 0),
        };
        RetentionInfo {
            // necro-allow rust/lossy-cast: the constant 50, declared above
            max_revisions_per_file: MAX_REVISIONS_PER_FILE as u32,
            max_history_bytes_per_project: MAX_HISTORY_BYTES_PER_PROJECT,
            revisions,
            bytes,
        }
    }
}

pub(crate) fn record_batch(p: &Project, files: &[(String, Vec<u8>)]) -> Result<String, String> {
    Store::of(p).record_batch(files)
}

/// One file's revisions, newest first, and what the project's history keeps.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileRevisions {
    pub revisions: Vec<Revision>,
    pub retention: RetentionInfo,
}

/// Have the history of what was `old` go by `new`, and an undo of a replace with it.
pub fn follow_rename(p: &Project, old: &Utf8UnixPath, new: &Utf8UnixPath) -> Result<(), String> {
    Store::of(p).follow_rename(old, new)
}

pub fn list(p: &Project, rel: &Utf8UnixPath) -> Vec<Revision> {
    Store::of(p).list(rel.as_str())
}

/// What the file `rel` holds, for a restore to replace: refused when history
/// could not keep it.
fn replaceable(p: &Project, rel: &Utf8UnixPath) -> Result<Option<Vec<u8>>, String> {
    let abs = crate::fs::resolve_write(p, rel.as_str())?;
    let current = crate::fs::read_there(&abs)
        .map_err(|e| format!("cannot read what the restore would replace: {e}"))?;
    if let Some(current) = &current {
        check_keepable(rel.as_str(), current.len())?;
    }
    Ok(current)
}

/// Write the revision `rev` back to the file `rel`, and return its text. What is
/// on disk goes into history first, so the restore is itself undoable: refused
/// when history cannot keep that, or when the revision is not UTF-8.
pub fn restore(
    p: &Project,
    own: &OwnWrites,
    rel: &Utf8UnixPath,
    rev: &str,
) -> Result<String, String> {
    let store = Store::of(p);
    let bytes = store.get(rel.as_str(), rev).ok_or(UNAVAILABLE)?;
    let text = String::from_utf8(bytes).map_err(|_| "the revision is not UTF-8 text")?;
    let current = replaceable(p, rel)?;
    if let Some(current) = &current {
        store.keep(rel.as_str(), current).map_err(not_kept)?;
    }
    let (rel, current) = (rel.as_str(), current.as_deref());
    crate::fs::write_over(p, own, rel, current, text.as_bytes())?;
    Ok(text)
}

/// Undo a replace batch: each file back on disk as it was. A file that cannot be
/// put back is left as it is and named in `skipped`. History holds what every file
/// has before the first is written.
pub fn restore_batch(p: &Project, own: &OwnWrites, batch: &str) -> Result<ReplaceUndone, String> {
    let store = Store::of(p);
    let index = store.read_index()?;
    let Some(Batch { files, .. }) = index.batches.get(batch) else {
        return Err(format!("unknown replace batch: {}", batch));
    };
    let mut done = ReplaceUndone {
        restored: Vec::new(),
        skipped: Vec::new(),
    };
    let mut back = Vec::new();
    for f in files.iter().cloned() {
        let prior = store.get_in(&index, f.rel.as_str(), &f.rev);
        let read = prior.ok_or(UNAVAILABLE.into());
        match read.and_then(|prior| Ok((prior, replaceable(p, &f.rel)?))) {
            Err(reason) => done.skipped.push(ReplaceSkipped { rel: f.rel, reason }),
            Ok((prior, current)) => back.push((f, prior, current)),
        }
    }
    let replaced = back.iter();
    let replaced = replaced.filter_map(|(f, _, now)| Some((f.rel.as_str(), now.as_deref()?)));
    store.keep_all(&replaced.collect::<Vec<_>>())?;
    for (f, prior, current) in back {
        match crate::fs::write_over(p, own, f.rel.as_str(), current.as_deref(), &prior) {
            Err(reason) => done.skipped.push(ReplaceSkipped { rel: f.rel, reason }),
            Ok(()) => done.restored.push(f),
        }
    }
    Ok(done)
}

pub fn retention(p: &Project) -> RetentionInfo {
    Store::of(p).retention()
}
