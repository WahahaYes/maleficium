//! App-local revision history: content-addressed blobs plus a per-project
//! index, keyed by `(project, relPath)`. Snapshots are taken on save and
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
use crate::watch::OwnWrites;
use mfw_structure::replace::BufferEdit;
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

const FORMAT: u32 = 2;

const UNAVAILABLE: &str = "the revision is not in history";

/// Why a save produced no revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum RevisionSkipReason {
    NotText,
    TooLarge,
    Unchanged,
    /// The save made the file: there was nothing to keep.
    NewFile,
    Unavailable,
    /// The project's history index exists but cannot be read; it is left
    /// untouched rather than replaced.
    IndexUnreadable,
}

impl RevisionSkipReason {
    /// Why history could not keep what it should have, as the end of a
    /// sentence about the file; none when there was nothing for it to keep.
    pub fn lost(self) -> Option<String> {
        match self {
            Self::NotText | Self::Unchanged | Self::NewFile => None,
            Self::TooLarge | Self::Unavailable | Self::IndexUnreadable => Some(in_words(self)),
        }
    }
}

/// One stored revision as it crosses the seam: opaque id, no hash, no path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Revision {
    pub rev: String,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    pub bytes: u64,
    /// The replace batch this revision was taken for.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub batch: Option<String>,
}

/// History caps and what one project currently holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RetentionInfo {
    pub max_revisions_per_file: u32,
    pub max_history_bytes_per_project: u64,
    pub min_revisions_kept_per_file: u32,
    pub snapshot_max_file_bytes: u64,
    /// Revisions currently held across the project.
    pub revisions: u32,
    /// Summed distinct blob bytes currently held.
    pub bytes: u64,
}

/// What recording one revision did: stored (possibly reusing a blob), or
/// why nothing was stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct RecordOutcome {
    pub stored: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rev: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub deduped: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<RevisionSkipReason>,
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
    /// The prior text of the files the caller keeps open.
    pub edits: Vec<BufferEdit>,
    /// The files left as they are.
    pub skipped: Vec<ReplaceSkipped>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Entry {
    rev: String,
    hash: String,
    at: u64,
    bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    batch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Batch {
    at: u64,
    files: Vec<BatchFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Index {
    v: u32,
    seq: u64,
    files: BTreeMap<String, Vec<Entry>>,
    #[serde(default)]
    batches: BTreeMap<String, Batch>,
}

impl Index {
    fn empty() -> Self {
        Index {
            v: FORMAT,
            seq: 0,
            files: BTreeMap::new(),
            batches: BTreeMap::new(),
        }
    }
}

/// Parse a stored index. Another format version is not read (starts empty);
/// a damaged index of this version is an error, so no caller replaces
/// history it could not read.
fn parse_index(raw: &str) -> Result<Index, String> {
    let j: serde_json::Value =
        serde_json::from_str(raw).map_err(|_| "history index is damaged".to_string())?;
    if j.get("v").and_then(|v| v.as_u64()) != Some(FORMAT as u64) {
        return Ok(Index::empty());
    }
    serde_json::from_value(j).map_err(|_| "history index is damaged".to_string())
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
        RevisionSkipReason::Unchanged => "it has not changed".to_string(),
        RevisionSkipReason::NewFile => "it is a new file".to_string(),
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

pub(crate) fn skipped(reason: RevisionSkipReason) -> RecordOutcome {
    RecordOutcome {
        stored: false,
        rev: None,
        deduped: None,
        reason: Some(reason),
    }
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

    /// Missing means no history yet; anything unreadable is an error.
    fn read_index(&self) -> Result<Index, String> {
        match std::fs::read_to_string(self.index_path()) {
            Ok(raw) => parse_index(&raw),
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

    /// Add one revision to `index` (blob written if new). `None` when the
    /// content equals the file's latest revision.
    fn add(
        &self,
        index: &mut Index,
        rel: &str,
        bytes: &[u8],
        batch: Option<&str>,
    ) -> Result<Option<(String, bool)>, String> {
        let hash = hash_bytes(bytes);
        let list = index.files.entry(rel.to_string()).or_default();
        if list.last().is_some_and(|e| e.hash == hash) {
            return Ok(None);
        }
        let blob = self.blob_path(&hash);
        let deduped = blob.exists();
        if !deduped {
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
            batch: batch.map(str::to_string),
        });
        Ok(Some((rev, deduped)))
    }

    /// Evict, persist, and drop blobs the eviction orphaned.
    fn commit(&self, mut index: Index) -> Result<(), String> {
        let before = live_hashes(&index);
        evict(&mut index);
        self.write_index(&index)?;
        self.sweep(&index, &before);
        Ok(())
    }

    /// Snapshot one file's content.
    pub fn record(&self, rel: &str, bytes: &[u8]) -> RecordOutcome {
        if let Some(r) = ineligible(rel, bytes.len() as u64) {
            return skipped(r);
        }
        let Ok(_lock) = self.lock() else {
            return skipped(RevisionSkipReason::Unavailable);
        };
        let Ok(mut index) = self.read_index() else {
            return skipped(RevisionSkipReason::IndexUnreadable);
        };
        match self.add(&mut index, rel, bytes, None) {
            Ok(None) => skipped(RevisionSkipReason::Unchanged),
            Ok(Some((rev, deduped))) => match self.commit(index) {
                Ok(()) => RecordOutcome {
                    stored: true,
                    rev: Some(rev),
                    deduped: Some(deduped),
                    reason: None,
                },
                Err(_) => skipped(RevisionSkipReason::Unavailable),
            },
            Err(_) => skipped(RevisionSkipReason::Unavailable),
        }
    }

    /// Makes sure history holds `current`, the content a write is about to
    /// replace, or says why it cannot.
    pub(crate) fn keep(&self, rel: &str, current: &[u8]) -> Result<(), RevisionSkipReason> {
        match self.record(rel, current).reason {
            None | Some(RevisionSkipReason::Unchanged) => Ok(()),
            Some(reason) => Err(reason),
        }
    }

    /// Makes sure history holds each file's `current`, as [`Store::keep`] does,
    /// in one write of the index.
    fn keep_all(&self, files: &[(&str, &[u8])]) -> Result<(), String> {
        if files.is_empty() {
            return Ok(());
        }
        let _lock = self.lock()?;
        let mut index = self.read_index()?;
        let mut new = false;
        for (rel, current) in files {
            new |= self.add(&mut index, rel, current, None)?.is_some();
        }
        if new { self.commit(index) } else { Ok(()) }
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
            let rev = match self.add(&mut index, rel, bytes, Some(&id))? {
                Some((rev, _)) => rev,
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
    pub fn list(&self, rel: &str) -> Vec<Revision> {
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
                        batch: e.batch.clone(),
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

    pub fn retention(&self) -> RetentionInfo {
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
            // necro-allow rust/lossy-cast: the constant 5, declared above
            min_revisions_kept_per_file: MIN_REVISIONS_KEPT_PER_FILE as u32,
            snapshot_max_file_bytes: SNAPSHOT_MAX_FILE_BYTES,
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

pub fn list(p: &Project, rel: &Utf8UnixPath) -> Vec<Revision> {
    Store::of(p).list(rel.as_str())
}

pub fn get(p: &Project, rel: &Utf8UnixPath, rev: &str) -> Result<Vec<u8>, String> {
    let bytes = Store::of(p).get(rel.as_str(), rev);
    bytes.ok_or_else(|| UNAVAILABLE.to_string())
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

/// Write a revision back to its file, snapshotting what is on disk first so the
/// restore is itself undoable: refused when history cannot keep that. Returns
/// the restored bytes.
pub fn restore(
    p: &Project,
    own: &OwnWrites,
    rel: &Utf8UnixPath,
    rev: &str,
) -> Result<Vec<u8>, String> {
    let store = Store::of(p);
    let bytes = store.get(rel.as_str(), rev).ok_or(UNAVAILABLE)?;
    let current = replaceable(p, rel)?;
    if let Some(current) = &current {
        store.keep(rel.as_str(), current).map_err(not_kept)?;
    }
    crate::fs::write_over(p, own, rel.as_str(), current.as_deref(), &bytes, true)?;
    Ok(bytes)
}

/// Undo a replace batch: each file back on disk as it was, but the files in
/// `keep_open`, whose text comes back in `edits` for the caller's buffers. A
/// file that cannot be put back, or that somebody has unsaved text of
/// (`unsaved`), is left as it is and named in `skipped`. History holds what
/// every file has before the first is written.
pub(crate) fn restore_batch(
    p: &Project,
    own: &OwnWrites,
    batch: &str,
    keep_open: &[Utf8UnixPathBuf],
    unsaved: &[Utf8UnixPathBuf],
) -> Result<ReplaceUndone, String> {
    let store = Store::of(p);
    let index = store.read_index()?;
    let Some(Batch { files, .. }) = index.batches.get(batch) else {
        return Err(format!("unknown replace batch: {}", batch));
    };
    let mut done = ReplaceUndone {
        restored: Vec::new(),
        edits: Vec::new(),
        skipped: Vec::new(),
    };
    let mut back = Vec::new();
    for f in files.iter().cloned() {
        let open = keep_open.contains(&f.rel);
        let prior = store.get_in(&index, f.rel.as_str(), &f.rev);
        let read = prior.ok_or(UNAVAILABLE.into()).and_then(|prior| {
            if open {
                return Ok((prior, None));
            }
            if unsaved.contains(&f.rel) {
                return Err("unsaved in an editor".into());
            }
            Ok((prior, replaceable(p, &f.rel)?))
        });
        match read {
            Err(reason) => done.skipped.push(ReplaceSkipped { rel: f.rel, reason }),
            Ok((prior, _)) if open => done.edits.push(BufferEdit {
                text: String::from_utf8_lossy(&prior).into_owned(),
                rel: f.rel,
            }),
            Ok((prior, current)) => back.push((f, prior, current)),
        }
    }
    let replaced = back.iter();
    let replaced = replaced.filter_map(|(f, _, now)| Some((f.rel.as_str(), now.as_deref()?)));
    store.keep_all(&replaced.collect::<Vec<_>>())?;
    for (f, prior, current) in back {
        match crate::fs::write_over(p, own, f.rel.as_str(), current.as_deref(), &prior, true) {
            Err(reason) => done.skipped.push(ReplaceSkipped { rel: f.rel, reason }),
            Ok(()) => done.restored.push(f),
        }
    }
    Ok(done)
}

pub fn retention(p: &Project) -> RetentionInfo {
    Store::of(p).retention()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_store(name: &str) -> (Store, PathBuf) {
        let dir = crate::test_scratch::dir(&format!("history-{}", name));
        let _ = std::fs::remove_dir_all(&dir);
        (Store::at(dir.join("history")), dir)
    }

    fn entry(rev: u64, hash: &str, at: u64, bytes: u64) -> Entry {
        Entry {
            rev: rev.to_string(),
            hash: hash.to_string(),
            at,
            bytes,
            batch: None,
        }
    }

    #[test]
    fn stores_and_lists_newest_first() {
        let (s, _) = tmp_store("list");
        assert!(s.record("main.tex", b"one").stored);
        assert!(s.record("main.tex", b"two").stored);
        let revs: Vec<String> = s.list("main.tex").into_iter().map(|r| r.rev).collect();
        assert_eq!(revs, ["2", "1"]);
        assert_eq!(s.get("main.tex", "1").unwrap(), b"one");
    }

    #[test]
    fn skips_unchanged_and_reuses_blobs() {
        let (s, _) = tmp_store("dedupe");
        s.record("a.tex", b"x");
        assert_eq!(
            s.record("a.tex", b"x").reason,
            Some(RevisionSkipReason::Unchanged)
        );
        s.record("a.tex", b"y");
        let back = s.record("a.tex", b"x");
        assert_eq!(back.deduped, Some(true));
        let other = s.record("b.tex", b"x");
        assert_eq!(other.deduped, Some(true));
        assert_eq!(s.retention().bytes, 2);
    }

    #[test]
    fn refuses_ineligible_and_writes_nothing() {
        let (s, dir) = tmp_store("ineligible");
        assert_eq!(
            s.record("fig.png", b"x").reason,
            Some(RevisionSkipReason::NotText)
        );
        let big = vec![b'a'; SNAPSHOT_MAX_FILE_BYTES as usize + 1];
        assert_eq!(
            s.record("big.tex", &big).reason,
            Some(RevisionSkipReason::TooLarge)
        );
        assert!(!dir.exists());
    }

    #[test]
    fn keeps_exact_bytes_that_are_not_utf8() {
        let (s, _) = tmp_store("bytes");
        let raw = [0xff, 0xfe, b'a', 0x00];
        s.record("x.tex", &raw);
        assert_eq!(s.get("x.tex", "1").unwrap(), raw);
    }

    #[test]
    fn refuses_to_replace_a_damaged_index() {
        let (s, _) = tmp_store("damaged");
        s.record("a.tex", b"x");
        std::fs::write(s.index_path(), r#"{"v":2,"seq":"#).unwrap();
        assert_eq!(
            s.record("a.tex", b"y").reason,
            Some(RevisionSkipReason::IndexUnreadable)
        );
        assert_eq!(
            std::fs::read_to_string(s.index_path()).unwrap(),
            r#"{"v":2,"seq":"#
        );
    }

    #[test]
    fn another_format_version_starts_empty() {
        let (s, _) = tmp_store("version");
        std::fs::create_dir_all(&s.dir).unwrap();
        std::fs::write(s.index_path(), r#"{"v":1,"seq":3,"files":{}}"#).unwrap();
        assert!(s.list("a.tex").is_empty());
        assert!(s.record("a.tex", b"x").stored);
    }

    #[test]
    fn caps_revisions_per_file_oldest_first() {
        let mut i = Index::empty();
        let list = (0..MAX_REVISIONS_PER_FILE as u64 + 3)
            .map(|n| entry(n, &format!("h{}", n), n, 1))
            .collect();
        i.files.insert("a.tex".into(), list);
        evict(&mut i);
        let l = &i.files["a.tex"];
        assert_eq!(l.len(), MAX_REVISIONS_PER_FILE);
        assert_eq!(l[0].rev, "3");
    }

    #[test]
    fn byte_cap_evicts_oldest_across_files_but_keeps_the_floor() {
        let tenth = MAX_HISTORY_BYTES_PER_PROJECT / 10;
        let mut i = Index::empty();
        let a = (0..7)
            .map(|n| entry(n, &format!("a{}", n), n, tenth))
            .collect();
        let b = (0..6)
            .map(|n| entry(10 + n, &format!("b{}", n), 100 + n, tenth))
            .collect();
        i.files.insert("a.tex".into(), a);
        i.files.insert("b.tex".into(), b);
        evict(&mut i);
        assert!(distinct_bytes(&i) <= MAX_HISTORY_BYTES_PER_PROJECT);
        // `a` is older, so it gives up revisions until it reaches the floor.
        assert_eq!(i.files["a.tex"].len(), MIN_REVISIONS_KEPT_PER_FILE);
        assert_eq!(i.files["a.tex"][0].rev, "2");
        assert_eq!(i.files["b.tex"].len(), 5);
        assert_eq!(i.files["b.tex"][0].rev, "11");

        let mut floor = Index::empty();
        let big = (0..MIN_REVISIONS_KEPT_PER_FILE as u64)
            .map(|n| entry(n, &format!("f{}", n), n, MAX_HISTORY_BYTES_PER_PROJECT))
            .collect();
        floor.files.insert("f.tex".into(), big);
        evict(&mut floor);
        assert_eq!(floor.files["f.tex"].len(), MIN_REVISIONS_KEPT_PER_FILE);
    }

    #[test]
    fn eviction_deletes_orphaned_blobs() {
        let (s, _) = tmp_store("sweep");
        for n in 0..MAX_REVISIONS_PER_FILE + 1 {
            s.record("a.tex", format!("v{}", n).as_bytes());
        }
        let first = s.blob_path(&hash_bytes(b"v0"));
        assert!(!first.exists());
        assert!(s.blob_path(&hash_bytes(b"v1")).exists());
    }

    #[test]
    fn restore_snapshots_current_content_first() {
        let own = &OwnWrites::default();
        let (p, dir) = &crate::test_scratch::project("restore", &[]);
        let s = Store::of(p);
        let abs = dir.join("main.tex");
        let restore = |rev: &str| restore(p, own, Utf8UnixPath::new("main.tex"), rev);
        s.record("main.tex", b"old");
        std::fs::write(&abs, b"new unsaved-to-history").unwrap();
        assert_eq!(restore("1").unwrap(), b"old");
        assert_eq!(std::fs::read(&abs).unwrap(), b"old");
        let prior = &s.list("main.tex")[0];
        assert_eq!(
            s.get("main.tex", &prior.rev).unwrap(),
            b"new unsaved-to-history"
        );
        assert!(restore("99").is_err());
        // Content history cannot keep is not overwritten.
        let big = vec![b'a'; SNAPSHOT_MAX_FILE_BYTES as usize + 1];
        std::fs::write(&abs, &big).unwrap();
        let err = restore("1").unwrap_err();
        assert!(err.contains("over 2 MB"), "{err}");
        assert_eq!(std::fs::read(&abs).unwrap(), big);
    }

    #[test]
    fn batch_records_prior_content() {
        let (s, _) = tmp_store("batch");
        s.record("a.tex", b"a0");
        let files = vec![
            ("a.tex".to_string(), b"a0".to_vec()),
            ("b.tex".to_string(), b"b0".to_vec()),
        ];
        let id = s.record_batch(&files).unwrap();
        let members = &s.read_index().unwrap().batches[&id].files;
        assert_eq!(members.len(), 2);
        assert_eq!(
            members[0].rev, "1",
            "unchanged content reuses the latest revision"
        );
        assert_eq!(s.list("b.tex")[0].batch.as_deref(), Some(id.as_str()));
    }

    #[test]
    fn batch_refuses_when_any_file_is_ineligible() {
        let (s, _) = tmp_store("batch-refuse");
        let files = vec![
            ("a.tex".to_string(), b"x".to_vec()),
            ("p.png".to_string(), b"y".to_vec()),
        ];
        assert!(s.record_batch(&files).is_err());
        assert!(s.list("a.tex").is_empty());
    }

    #[test]
    fn keeps_the_newest_batches() {
        let (s, _) = tmp_store("batch-cap");
        let mut ids = Vec::new();
        for n in 0..MAX_BATCHES + 2 {
            ids.push(
                s.record_batch(&[("a.tex".to_string(), format!("{}", n).into_bytes())])
                    .unwrap(),
            );
        }
        let batches = s.read_index().unwrap().batches;
        assert!(!batches.contains_key(&ids[0]));
        assert_eq!(batches[ids.last().unwrap()].files.len(), 1);
    }

    #[test]
    fn writes_only_under_the_history_home() {
        let (s, dir) = tmp_store("footprint");
        s.record("a.tex", b"x");
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, [std::ffi::OsString::from("history")]);
    }

    #[test]
    fn unwritable_history_dir_names_dir_and_xdg_override() {
        let dir = crate::test_scratch::dir("history-unwritable");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let blocker = dir.join("file");
        std::fs::write(&blocker, b"x").unwrap();
        let s = Store::at(blocker.join("history"));
        let err = s
            .record_batch(&[("a.tex".to_string(), b"x".to_vec())])
            .unwrap_err();
        assert!(
            err.contains(&blocker.join("history").to_string_lossy().to_string()),
            "{err}"
        );
    }
}
