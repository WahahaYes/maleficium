//! Replace across a project: preview a plan and apply it by token. Apply refuses
//! the whole plan when any file it covers has changed since the preview, takes no
//! writes or would grow past what history keeps. Before anything is written, every
//! file's prior content goes into one history batch, so one undo
//! ([`history::restore_batch`]) restores them all. When a write fails, the files
//! already written get their old text back.

use typed_path::Utf8UnixPath;

use std::io::Read;
use std::sync::{Mutex, MutexGuard};

use crate::watch::OwnWrites;
use crate::{Project, RootId, fs, history, live, unsaved};
use mfw_structure::replace::{self, Planned, ReplaceApplied, ReplacePreview};
use mfw_structure::search::Query;

/// Plans held for apply; the oldest is dropped past this.
const MAX_PLANS: usize = 8;

struct Held {
    root_id: RootId,
    files: Vec<Planned>,
    replacements: u32,
}

/// Plans held for apply, keyed by token, oldest first.
#[derive(Default)]
pub struct Plans(Mutex<Vec<(String, Held)>>);

impl Plans {
    fn held(&self) -> MutexGuard<'_, Vec<(String, Held)>> {
        crate::lock(&self.0)
    }
}

/// Plan replacing every match of `q` with `replacement`.
pub fn preview(
    p: &Project,
    plans: &Plans,
    q: &Query,
    replacement: &str,
    main_rel: Option<&Utf8UnixPath>,
) -> Result<ReplacePreview, String> {
    let (files, hunks_truncated) = live::with(p, |l| {
        replace::plan(&l.index, q, replacement, main_rel.map(Utf8UnixPath::as_str))
    })?;
    let replacements = files.iter().map(|f| f.file.replacements).sum();
    let seed = format!(
        "{}\0{}\0{:?}\0{}",
        p.id,
        replacement,
        q,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let token = format!(
        "r{}",
        mfw_structure::revision(
            std::iter::once(("plan", seed.as_str())).chain(
                files
                    .iter()
                    .map(|f| (f.file.rel.as_str(), f.file.revision.as_str()))
            )
        )
    );
    let out = ReplacePreview {
        token: token.clone(),
        files: files.iter().map(|f| f.file.clone()).collect(),
        replacements,
        hunks_truncated,
    };
    let mut held = plans.held();
    held.push((
        token,
        Held {
            root_id: p.id,
            files,
            replacements,
        },
    ));
    while held.len() > MAX_PLANS {
        held.remove(0);
    }
    Ok(out)
}

/// Apply a previewed plan. Refused when another client has unsaved text of one of
/// its files. Every file is in the returned history batch.
pub fn apply(
    p: &Project,
    own: &OwnWrites,
    plans: &Plans,
    token: &str,
) -> Result<ReplaceApplied, String> {
    let held = {
        let mut plans = plans.held();
        let i = plans
            .iter()
            .position(|(t, h)| t == token && h.root_id == p.id)
            .ok_or_else(|| "unknown or expired replace plan: preview again".to_string())?;
        plans.remove(i).1
    };
    let stale: Vec<String> = live::with(p, |l| {
        held.files
            .iter()
            .filter(|f| {
                l.index.get(f.file.rel.as_str()).map(|v| v.revision)
                    != Some(f.file.revision.as_str())
            })
            .map(|f| f.file.rel.to_string())
            .collect()
    });
    unchanged(&stale)?;
    // The undo keeps the text it replaces, so history must take the new text too.
    for f in &held.files {
        history::check_keepable(f.file.rel.as_str(), f.after.len())
            .map_err(|e| format!("nothing replaced, the new text of {e}"))?;
    }
    // Each write refuses this again. Here nothing is written yet. First, as the file
    // under an unsaved text may be gone.
    let named = held.files.iter().map(|f| p.root.join(f.file.rel.as_str()));
    unsaved::spare(p, own.client, &named.collect::<Vec<_>>())
        .map_err(|e| format!("nothing replaced, {e}"))?;
    // The index can lag behind the disk, and holds an unsaved buffer's text.
    let mut stale = Vec::new();
    for f in &held.files {
        let abs = fs::resolve_in(p, f.file.rel.as_str())?;
        let mut disk = Vec::new();
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(abs)
            .and_then(|mut file| file.read_to_end(&mut disk))
            .map_err(|e| format!("nothing replaced, cannot write {}: {e}", f.file.rel))?;
        if disk != f.before.as_bytes() {
            stale.push(f.file.rel.to_string());
        }
    }
    unchanged(&stale)?;
    let prior: Vec<(String, Vec<u8>)> = held
        .files
        .iter()
        .map(|f| (f.file.rel.to_string(), f.before.clone().into_bytes()))
        .collect();
    let batch = history::record_batch(p, &prior)?;
    // Before the first write, so that a history that fails replaces nothing.
    let after = held.files.iter();
    let after = after.map(|f| (f.file.rel.as_str(), f.after.as_bytes()));
    history::Store::of(p).keep_all(&after.collect::<Vec<_>>())?;
    let mut written = Vec::new();
    for (i, f) in held.files.iter().enumerate() {
        let (rel, before) = (f.file.rel.as_str(), f.before.as_bytes());
        let done = fs::write_over(p, own, rel, Some(before), f.after.as_bytes());
        if let Err(e) = done {
            return Err(format!("{e}{}", put_back(p, own, &held.files[..i])));
        }
        written.push(f.file.rel.clone());
    }
    Ok(ReplaceApplied {
        batch,
        written,
        replacements: held.replacements,
    })
}

/// Gives the files a replace wrote their old text back, but for one that has
/// changed since. Returns what came of it, in words.
fn put_back(p: &Project, own: &OwnWrites, written: &[Planned]) -> String {
    let stuck: Vec<&str> = written
        .iter()
        .filter(|f| {
            let (before, after) = (f.before.as_bytes(), f.after.as_bytes());
            fs::write_over(p, own, f.file.rel.as_str(), Some(after), before).is_err()
        })
        .map(|f| f.file.rel.as_str())
        .collect();
    if written.is_empty() {
        String::new()
    } else if stuck.is_empty() {
        "; the files before it are put back".to_string()
    } else {
        format!(
            "; the files before it are put back, but for {}, whose old text is in history",
            stuck.join(", ")
        )
    }
}

/// Refuses a plan whose files in `stale` do not hold the text it was made from.
fn unchanged(stale: &[String]) -> Result<(), String> {
    if stale.is_empty() {
        return Ok(());
    }
    Err(format!(
        "changed since the preview or unsaved in an editor, nothing replaced: {}",
        stale.join(", ")
    ))
}
