//! Runtime approvals. A custom runtime is author code: a package the
//! project installs (`runtimes/<name>@<major>/`) or an html folder
//! (`html:<folder>`, [`crate::runtimes::anonymous`]). It runs only when the
//! user approved it at its current digest; first-party runtime widgets
//! (model, video, table, chart) are exempt.
//!
//! An approval binds the project (its canonical root), the runtime ref, its
//! content digest and the origins it declares. Approvals live in the app
//! data dir, keyed by the project path, never in the project: a cloned or
//! downloaded project carries none, and nothing inside a project is read as
//! one. Any edit changes the digest and the runtime is unapproved again.
//!
//! Auto-approval is a per-project setting, off by default: content changes
//! are approved without asking, but never a first approval, a revocation, a
//! change of licence or vendored libraries, or an origin the last approval
//! did not cover; a revocation is sticky across digests.
//!
//! The [`Store`] lives on the [`Core`]. Core reads it through [`Reader`];
//! only the app's user actions review or write it ([`Writer`]), through
//! dedicated desktop commands. They are not
//! operations of the shared contract (`api::Request`) and no MCP tool
//! calls them; MCP reads status and the mode only. A malformed or
//! unreadable store fails closed: nothing is approved and auto is off.
//!
//! Check and use share one read: [`Reader::check`] returns the snapshot it
//! judged, and the exporter and the poster renderer fold exactly those
//! files. An invalid or missing runtime is never judged.

use crate::Core;
use crate::runtimes::RuntimeManifest;
use crate::widgets::{Widget, WidgetCsp, WidgetType};
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

pub use maleficium_events::RuntimeDecision;
use maleficium_events::{Actor, AppEvent, BusEvent, EventKind, EventScope, WidgetApprovalCause};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use ts_rs::TS;

/// Where the user approves widgets; every approval_required result names it.
pub const PANEL: &str = "View > Widgets";
/// Domain tag hashed first: a digest of another format can never collide.
const DIGEST_DOMAIN: &[u8] = b"maleficium widget digest 1\0";
/// A widget folder larger than this is refused (never approvable).
pub const MAX_FILES: usize = 4096;
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;
const STORE_FORMAT: u32 = 2;
const STORE_FILE: &str = "store.json";
const BLOBS: &str = "blobs";
/// Review text is shown up to this size; larger or binary files are listed.
const REVIEW_TEXT_MAX: usize = 256 * 1024;

/// How an approved widget got its approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum ApprovedVia {
    /// The user approved exactly this digest.
    User,
    /// The project's auto-approval covers it (a content change, no origin
    /// beyond the last explicit approval).
    Auto,
}

/// Approved: the widget may run, exactly as snapshotted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct WidgetApproved {
    /// The first widget of the document using the runtime.
    pub widget: String,
    #[schemars(with = "String")]
    #[ts(as = "String")]
    pub path: Utf8UnixPathBuf,
    pub digest: String,
    pub via: ApprovedVia,
    pub declared_origins: WidgetCsp,
    /// The digest the user last approved, when it differs (auto-approved).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub approved_digest: Option<String>,
    pub auto_approve: bool,
    pub runtime: Box<RuntimeInfo>,
}

/// One vendored library of a runtime, as an approval records it.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema, TS,
)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VendoredId {
    pub name: String,
    pub version: String,
    pub license: String,
}

/// What the user decides on: a custom runtime's facts (an html folder's
/// are its ref, its widgets and its origins: it declares nothing else).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeInfo {
    /// `<name>@<major>`.
    pub reference: String,
    pub version: String,
    pub title: String,
    pub description: String,
    pub authors: Vec<String>,
    pub license: String,
    pub vendored: Vec<VendoredId>,
    pub webgl: bool,
    /// The video players it may ask the reader to frame (`youtube`, `vimeo`).
    pub players: Vec<String>,
    /// The widgets of the document that use it, in document order.
    pub widgets: Vec<String>,
    /// The static scan's warnings (`<file>:<line>: <message>`).
    pub warnings: Vec<String>,
}

/// Not approved: a normal result (never a tool error) that tells an agent
/// what happened and what only the user can do about it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRequired {
    /// The first widget of the document using the runtime.
    pub widget: String,
    #[schemars(with = "String")]
    #[ts(as = "String")]
    pub path: Utf8UnixPathBuf,
    pub digest: String,
    pub cause: WidgetApprovalCause,
    pub declared_origins: WidgetCsp,
    /// The digest the user last approved, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub approved_digest: Option<String>,
    /// The origins that approval covered, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub approved_origins: Option<WidgetCsp>,
    pub auto_approve: bool,
    /// Where in the app the user approves it.
    pub panel: String,
    /// What the calling operation did instead of running the widget.
    pub what_happens: String,
    pub user_action: String,
    pub agent_must_not: Vec<String>,
    /// Plain language an agent can relay to the user.
    pub message: String,
    pub runtime: Box<RuntimeInfo>,
}

/// One runtime's approval state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum WidgetApprovalStatus {
    Approved(WidgetApproved),
    ApprovalRequired(ApprovalRequired),
}

impl WidgetApprovalStatus {
    pub fn is_approved(&self) -> bool {
        matches!(self, Self::Approved(_))
    }
}

/// A runtime that cannot be judged (missing, invalid, unreadable): it
/// never runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct WidgetUnavailable {
    /// `<name>@<major>` or `html:<folder>`.
    pub runtime: String,
    pub widget: String,
    #[schemars(with = "String")]
    #[ts(as = "String")]
    pub path: Utf8UnixPathBuf,
    pub error: String,
}

/// Every custom runtime of a compiled main file with its approval state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct WidgetsStatus {
    /// The project's auto-approval setting (only the user changes it).
    pub auto_approve: bool,
    /// How many runtimes wait for the user.
    pub pending: u32,
    /// Every custom runtime the document uses, one entry per ref (`widget`
    /// is the first widget using it, `path` is `runtimes/<ref>` or the html
    /// folder).
    pub runtimes: Vec<WidgetApprovalStatus>,
    /// Runtimes that cannot be judged (missing, invalid, unreadable): they
    /// never run.
    pub unavailable: Vec<WidgetUnavailable>,
    /// First-party runtime widgets: they need no approval.
    pub exempt: Vec<String>,
    /// Set when the approval store could not be read: it counts as empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub store_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum FileChange {
    Added,
    Removed,
    Modified,
    Unchanged,
}

/// One file of a runtime against the last approved content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFile {
    pub path: String,
    pub change: FileChange,
    /// Approved text; absent for an added, binary or large file.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub before: Option<String>,
    /// Current text; absent for a removed, binary or large file.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub after: Option<String>,
    /// Shown without text: not UTF-8, or over the review size.
    pub binary: bool,
}

/// What the user reviews before approving: the current state and each file
/// against the last approved content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeReview {
    pub status: WidgetApprovalStatus,
    pub files: Vec<ReviewFile>,
}

/// The user's decision on one custom runtime at the digest they reviewed.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeDecisionParams {
    pub root_id: String,
    #[serde(deserialize_with = "crate::fs::de::rel")]
    #[ts(as = "String")]
    pub main_rel: Utf8UnixPathBuf,
    /// `<name>@<major>` or `html:<folder>`.
    pub runtime: String,
    /// The digest shown for review: the decision is refused if the package
    /// no longer hashes to it (a revocation too).
    pub digest: String,
    pub decision: RuntimeDecision,
}

/// The custom runtime whose decision the user drops: it asks again as
/// never approved.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeForgetParams {
    pub root_id: String,
    /// `<name>@<major>` or `html:<folder>`.
    pub runtime: String,
}

/// The user's auto-approval setting for one project.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WidgetAutoApproveParams {
    pub root_id: String,
    pub on: bool,
}

// ---- digest ---------------------------------------------------------------

fn put(h: &mut Sha256, bytes: &[u8]) {
    h.update((bytes.len() as u64).to_le_bytes());
    h.update(bytes);
}

/// The content digest: sha256 over a domain tag, then every file as
/// length-prefixed (relative path, bytes) in sorted path order, then the
/// declared origins per directive, sorted. Length prefixes keep it
/// unambiguous; the origins are covered even when they come from outside
/// the folder.
pub fn digest(files: &BTreeMap<String, Vec<u8>>, origins: &WidgetCsp) -> String {
    let mut h = Sha256::new();
    h.update(DIGEST_DOMAIN);
    h.update((files.len() as u64).to_le_bytes());
    for (path, bytes) in files {
        put(&mut h, path.as_bytes());
        put(&mut h, bytes);
    }
    let o = normalized(origins);
    for list in [&o.connect_domains, &o.resource_domains, &o.frame_domains] {
        h.update((list.len() as u64).to_le_bytes());
        for origin in list {
            put(&mut h, origin.as_bytes());
        }
    }
    hex(&h.finalize())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn normalized(o: &WidgetCsp) -> WidgetCsp {
    let tidy = |v: &Vec<String>| {
        let mut v = v.clone();
        v.sort();
        v.dedup();
        v
    };
    WidgetCsp {
        connect_domains: tidy(&o.connect_domains),
        resource_domains: tidy(&o.resource_domains),
        frame_domains: tidy(&o.frame_domains),
    }
}

/// `now` reaches an origin `then` did not cover, for any directive.
fn widens(now: &WidgetCsp, then: &WidgetCsp) -> bool {
    let beyond = |a: &Vec<String>, b: &Vec<String>| a.iter().any(|o| !b.contains(o));
    beyond(&now.connect_domains, &then.connect_domains)
        || beyond(&now.resource_domains, &then.resource_domains)
        || beyond(&now.frame_domains, &then.frame_domains)
}

fn origin_list(o: &WidgetCsp) -> String {
    let all: Vec<&str> = o
        .connect_domains
        .iter()
        .chain(&o.resource_domains)
        .chain(&o.frame_domains)
        .map(String::as_str)
        .collect();
    all.join(", ")
}

// ---- snapshot -------------------------------------------------------------

/// Read one regular file found by the walk, refusing it if the path now
/// names something else (swapped for a symlink or another file between the
/// listing and the open) or resolves outside the folder.
fn read_pinned(
    path: &Path,
    listed: &std::fs::Metadata,
    dir: &Path,
    noun: &str,
) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let shown = path.display();
    let f = std::fs::File::open(path).map_err(|e| format!("cannot read {shown}: {e}"))?;
    let m = f
        .metadata()
        .map_err(|e| format!("cannot read {shown}: {e}"))?;
    if !m.is_file() {
        return Err(format!("{shown} is not a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if (m.dev(), m.ino()) != (listed.dev(), listed.ino()) {
            return Err(format!("{shown} changed while the folder was read"));
        }
    }
    #[cfg(not(unix))]
    let _ = listed;
    let canon = dunce::canonicalize(path).map_err(|e| format!("cannot resolve {shown}: {e}"))?;
    if !canon.starts_with(dir) {
        return Err(format!("{shown} resolves outside the {noun}"));
    }
    let mut bytes = Vec::new();
    f.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read {shown}: {e}"))?;
    Ok(bytes)
}

/// What a walk reads, for its messages.
const HTML_FOLDER: &str = "html folder";
const RUNTIME_FOLDER: &str = "runtime folder";

fn walk(
    dir: &Path,
    cur: &Path,
    prefix: &str,
    files: &mut BTreeMap<String, Vec<u8>>,
    total: &mut u64,
    noun: &str,
) -> Result<(), String> {
    let rd = std::fs::read_dir(cur).map_err(|e| format!("cannot list {}: {e}", cur.display()))?;
    for entry in rd {
        let entry = entry.map_err(|e| format!("cannot list {}: {e}", cur.display()))?;
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| format!("a file name under {} is not UTF-8", cur.display()))?;
        let rel = if prefix.is_empty() {
            name.to_string()
        } else {
            format!("{prefix}/{name}")
        };
        let path = entry.path();
        let meta =
            std::fs::symlink_metadata(&path).map_err(|e| format!("cannot read {rel}: {e}"))?;
        let t = meta.file_type();
        if t.is_symlink() {
            return Err(format!(
                "the {noun} holds a symlink ({rel}): replace it with a copy so its content can be approved"
            ));
        }
        if t.is_dir() {
            walk(dir, &path, &rel, files, total, noun)?;
        } else if t.is_file() {
            if files.len() >= MAX_FILES {
                return Err(format!("the {noun} holds more than {MAX_FILES} files"));
            }
            let bytes = read_pinned(&path, &meta, dir, noun)?;
            *total += bytes.len() as u64;
            if *total > MAX_BYTES {
                return Err(format!(
                    "the {noun} is larger than {} MiB",
                    MAX_BYTES / (1024 * 1024)
                ));
            }
            files.insert(rel, bytes);
        } else {
            return Err(format!(
                "{rel} in the {noun} is not a regular file or folder"
            ));
        }
    }
    Ok(())
}

/// The canonical folder relative to the canonical root, `/`-separated.
fn rel_key(root: &Path, dir: &Path) -> Result<String, String> {
    let rel = crate::fs::rel_to(root, dir)?;
    Ok(if rel.as_str().is_empty() {
        ".".to_string()
    } else {
        rel.into_string()
    })
}

// ---- store ----------------------------------------------------------------

/// The user's decision on one custom runtime of a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RuntimeRecord {
    decision: RuntimeDecision,
    digest: String,
    license: String,
    /// Sorted.
    vendored: Vec<VendoredId>,
    /// The origins it declared at the decision.
    origins: WidgetCsp,
    /// sha256 of each file at the decision, by path (blobs, for review).
    files: BTreeMap<String, String>,
    decided_at: u64,
}

/// One project's approvals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Approvals {
    format: u32,
    /// The canonical project root this store belongs to.
    root: String,
    auto_approve: bool,
    /// Custom runtime decisions by ref.
    runtimes: BTreeMap<String, RuntimeRecord>,
}

impl Approvals {
    fn empty(root: &Path) -> Self {
        Self {
            format: STORE_FORMAT,
            root: root.to_string_lossy().into_owned(),
            auto_approve: false,
            runtimes: BTreeMap::new(),
        }
    }
}

/// The approval store: every project's approvals under one folder of the
/// data dir. Reads load fresh from disk; a write reads, changes and writes
/// a project's approvals whole, one writer at a time.
#[derive(Debug)]
pub struct Store {
    base: PathBuf,
    write: Mutex<()>,
}

impl Store {
    pub(crate) fn new(base: PathBuf) -> Self {
        Self {
            base,
            write: Mutex::new(()),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, ()>, String> {
        self.write
            .lock()
            .map_err(|_| "approval store lock poisoned".to_string())
    }

    /// `<base>/approvals/<sha256(root)[..32]>`. Refused when it would sit
    /// inside the project (an app-data dir under the project root):
    /// approvals must never live in the project tree.
    fn project_dir(&self, root: &Path) -> Result<PathBuf, String> {
        let key = crate::bundle::sha_of(root.as_os_str().as_encoded_bytes());
        let dir = self.base.join("approvals").join(&key[..32]);
        if crate::guard::resolved(&self.base).starts_with(root) || dir.starts_with(root) {
            return Err(format!(
                "the approval store ({}) is inside the project: approvals are never kept in a project",
                self.base.display()
            ));
        }
        Ok(dir)
    }

    /// The project's approvals. Missing means empty; unreadable, malformed,
    /// of another format or another root means empty too, with the reason:
    /// it fails closed.
    fn load(&self, root: &Path) -> (Approvals, Option<String>) {
        let dir = match self.project_dir(root) {
            Ok(d) => d,
            Err(e) => return (Approvals::empty(root), Some(e)),
        };
        let raw = match std::fs::read(dir.join(STORE_FILE)) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return (Approvals::empty(root), None);
            }
            Err(e) => {
                return (
                    Approvals::empty(root),
                    Some(format!("approval store unreadable: {e}")),
                );
            }
        };
        match serde_json::from_slice::<Approvals>(&raw) {
            Ok(s) if s.format != STORE_FORMAT => (
                Approvals::empty(root),
                Some(format!("approval store has format {}", s.format)),
            ),
            Ok(s) if s.root != root.to_string_lossy() => (
                Approvals::empty(root),
                Some("approval store belongs to another project".to_string()),
            ),
            Ok(s) => (s, None),
            Err(e) => (
                Approvals::empty(root),
                Some(format!("approval store is malformed: {e}")),
            ),
        }
    }

    /// Store the project's approvals and drop blobs no record names.
    fn save(&self, root: &Path, approvals: &Approvals) -> Result<(), String> {
        let dir = self.project_dir(root)?;
        let json = serde_json::to_vec_pretty(approvals).map_err(|e| e.to_string())?;
        write_atomic(&dir.join(STORE_FILE), &json)?;
        let keep: std::collections::BTreeSet<&String> = approvals
            .runtimes
            .values()
            .flat_map(|r| r.files.values())
            .collect();
        if let Ok(rd) = std::fs::read_dir(dir.join(BLOBS)) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !keep.contains(&name) {
                    // necro-allow rust/swallowed-error: best-effort cleanup; an unreferenced blob that stays is pruned again on the next save
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        Ok(())
    }

    fn put_blobs(
        &self,
        root: &Path,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<BTreeMap<String, String>, String> {
        let blobs = self.project_dir(root)?.join(BLOBS);
        let mut out = BTreeMap::new();
        for (path, bytes) in files {
            let sha = crate::bundle::sha_of(bytes);
            let at = blobs.join(&sha);
            if !at.is_file() {
                write_atomic(&at, bytes)?;
            }
            out.insert(path.clone(), sha);
        }
        Ok(out)
    }

    fn get_blob(&self, root: &Path, sha: &str) -> Option<Vec<u8>> {
        if !valid_sha(sha) {
            return None;
        }
        let bytes = std::fs::read(self.project_dir(root).ok()?.join(BLOBS).join(sha)).ok()?;
        (crate::bundle::sha_of(&bytes) == sha).then_some(bytes)
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    let dir = path.parent().ok_or("approval store has no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("approval store unreachable: {e}"))?;
    let tmp = dir.join(format!(
        ".{}.{}.{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("x"),
        std::process::id(),
        crate::eventlog::now_ms()
    ));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let result = (|| {
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        // necro-allow rust/swallowed-error: best-effort cleanup; a failure leaves a hidden temp file in the store folder that nothing reads
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(|e| format!("approval store unwritable: {e}"))
}

fn valid_sha(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

// ---- verdict --------------------------------------------------------------

fn agent_must_not(what: &str) -> Vec<String> {
    vec![
        "Do not retry or poll in a loop: this stays approval_required until the user acts in the app.".to_string(),
        format!("Do not try to approve it: no tool approves {what}s or changes auto-approval, and nothing in the project counts as an approval."),
        format!("Do not rename, copy or rewrite the {what} to get around this: approval follows its content digest and declared origins."),
    ]
}

// ---- operations -----------------------------------------------------------

/// Reads the approvals: what core judges with (compile, export) and what
/// the shared contract and MCP report.
#[derive(Clone, Copy)]
pub struct Reader<'a>(pub &'a Core);

impl Reader<'_> {
    /// Every custom runtime of `main_rel`'s last compile with its approval
    /// state.
    pub fn status(&self, root_id: &str, main_rel: &Utf8UnixPath) -> Result<WidgetsStatus, String> {
        let cx = self.0;
        let root = crate::fs::session_root(cx, root_id)?;
        let list = crate::widgets::widgets(cx, root_id, main_rel)?;
        let (store, store_error) = cx.approvals().load(&root);
        let mut out = WidgetsStatus {
            auto_approve: store.auto_approve,
            pending: 0,
            unavailable: Vec::new(),
            exempt: list
                .widgets
                .iter()
                .filter(|w| w.kind != WidgetType::Custom)
                .map(|w| w.id.clone())
                .collect(),
            store_error,
            runtimes: Vec::new(),
        };
        for (reference, users) in runtime_users(&list.widgets) {
            let unavailable = |path: Utf8UnixPathBuf, error: String| WidgetUnavailable {
                runtime: reference.clone(),
                widget: users.widgets[0].clone(),
                path,
                error,
            };
            match snapshot_runtime(cx, root_id, &reference, &users.origins) {
                Ok(snap) => match &snap.manifest {
                    Some(m) => {
                        let s = judge_runtime(&store, &reference, &snap, m, &users.widgets);
                        if !s.is_approved() {
                            out.pending += 1;
                        }
                        out.runtimes.push(s);
                    }
                    None => out.unavailable.push(unavailable(
                        snap.path.clone(),
                        snap.invalid.clone().unwrap_or_default(),
                    )),
                },
                Err(error) => out
                    .unavailable
                    .push(unavailable(runtime_path(&reference), error)),
            }
        }
        Ok(out)
    }

    /// Whether runtime `reference` (used by `users` of the document) may
    /// run, judged on one snapshot of it. The exporter folds
    /// `snapshot.files` when approved, never a fresh read. `Err` when it is
    /// not there.
    pub fn check(
        &self,
        root_id: &str,
        reference: &str,
        users: &Users,
    ) -> Result<RuntimeChecked, String> {
        let cx = self.0;
        let root = crate::fs::session_root(cx, root_id)?;
        let snapshot = snapshot_runtime(cx, root_id, reference, &users.origins)?;
        let (store, _) = cx.approvals().load(&root);
        let status = snapshot
            .manifest
            .as_ref()
            .map(|m| judge_runtime(&store, reference, &snapshot, m, &users.widgets));
        Ok(RuntimeChecked { status, snapshot })
    }
}

fn text_of(bytes: &[u8]) -> Option<String> {
    (bytes.len() <= REVIEW_TEXT_MAX)
        .then(|| std::str::from_utf8(bytes).ok().map(str::to_string))
        .flatten()
}

/// Each file of a folder now against the approved content (`approved`:
/// path to blob sha).
fn diff_files(
    store: &Store,
    root: &Path,
    current: &BTreeMap<String, Vec<u8>>,
    approved: &BTreeMap<String, String>,
) -> Vec<ReviewFile> {
    let mut files = Vec::new();
    let mut paths: std::collections::BTreeSet<&String> = current.keys().collect();
    paths.extend(approved.keys());
    for path in paths {
        let now = current.get(path);
        let then_sha = approved.get(path);
        let then = then_sha.and_then(|s| store.get_blob(root, s));
        let change = match (now, then_sha) {
            (Some(_), None) => FileChange::Added,
            (None, _) => FileChange::Removed,
            (Some(b), Some(s)) if crate::bundle::sha_of(b) == *s => FileChange::Unchanged,
            (Some(_), Some(_)) => FileChange::Modified,
        };
        let before = then.as_deref().and_then(text_of);
        let after = now.and_then(|b| text_of(b));
        let binary = now.is_some_and(|b| text_of(b).is_none())
            || then.as_deref().is_some_and(|b| text_of(b).is_none());
        files.push(ReviewFile {
            path: path.clone(),
            change,
            before,
            after,
            binary,
        });
    }
    files
}

// ---- custom runtimes ------------------------------------------------------

/// A runtime read once: every file that was hashed, the manifest checked
/// on those bytes ([`crate::runtimes::check_package`], or
/// [`crate::runtimes::anonymous`] for an html folder), or why it is
/// invalid. The exporter folds exactly these files.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeSnapshot {
    /// The canonical folder.
    pub dir: PathBuf,
    /// `runtimes/<ref>`, or the html folder, root-relative.
    pub path: Utf8UnixPathBuf,
    pub files: BTreeMap<String, Vec<u8>>,
    pub digest: String,
    /// The checked manifest; `None` when the package is invalid.
    pub manifest: Option<RuntimeManifest>,
    /// Why the package is invalid (never approvable), if it is.
    pub invalid: Option<String>,
    /// The static scan's warnings, `<file>:<line>: <message>`.
    pub warnings: Vec<String>,
}

/// The message of a runtime folder that is not there.
pub fn not_installed(reference: &str) -> String {
    match crate::runtimes::html_folder(reference) {
        Some(folder) => format!("runtime {reference}: {folder} is not a folder of the project"),
        None => format!(
            "runtime {reference}: not installed in this project (no {}/{reference}/{})",
            crate::runtimes::RUNTIMES_DIR,
            crate::runtimes::MANIFEST
        ),
    }
}

/// Where runtime `reference` lives, root-relative: `runtimes/<ref>`, or
/// the html folder it names.
fn runtime_path(reference: &str) -> Utf8UnixPathBuf {
    match crate::runtimes::html_folder(reference) {
        Some(folder) => Utf8UnixPathBuf::from(folder),
        None => Utf8UnixPathBuf::from(format!("{}/{reference}", crate::runtimes::RUNTIMES_DIR)),
    }
}

/// An invalid runtime's snapshot: nothing hashed, never approvable.
fn invalid_snapshot(dir: PathBuf, path: Utf8UnixPathBuf, why: String) -> RuntimeSnapshot {
    RuntimeSnapshot {
        dir,
        path,
        files: BTreeMap::new(),
        digest: digest(&BTreeMap::new(), &WidgetCsp::default()),
        manifest: None,
        invalid: Some(why),
        warnings: Vec::new(),
    }
}

/// Read runtime `reference` of the project once: `runtimes/<ref>` (the
/// confined walk, then the package check and the static scan) or an html
/// folder ([`snapshot_html`]). `macro_origins` are the origins its widgets'
/// own options declare (an html folder's only). `Err` only when it is not
/// there; one that cannot be read or does not pass is a snapshot with
/// `invalid` set.
pub fn snapshot_runtime(
    cx: &Core,
    root_id: &str,
    reference: &str,
    macro_origins: &WidgetCsp,
) -> Result<RuntimeSnapshot, String> {
    if let Some(folder) = crate::runtimes::html_folder(reference) {
        return snapshot_html(cx, root_id, reference, folder, macro_origins);
    }
    let root = crate::fs::session_root(cx, root_id)?;
    let path = runtime_path(reference);
    if !crate::runtimes::valid_ref(reference) {
        return Err(format!(
            "runtime `{reference}` is not <name>@<major> (or names a reserved runtime)"
        ));
    }
    let lexical = root.join(path.as_str());
    if std::fs::symlink_metadata(&lexical).is_err()
        || std::fs::symlink_metadata(lexical.join(crate::runtimes::MANIFEST)).is_err()
    {
        return Err(not_installed(reference));
    }
    let invalid = |dir: PathBuf, e: String| {
        invalid_snapshot(dir, path.clone(), format!("runtime {reference}: {e}"))
    };
    let dir = match crate::fs::resolve_in(cx, root_id, path.as_str()) {
        Ok(d) => d,
        Err(e) => return Ok(invalid(lexical, e)),
    };
    match rel_key(&root, &dir) {
        Ok(k) if k == path && dir.is_dir() => {}
        _ => {
            return Ok(invalid(
                dir,
                format!("{path} is a link or not a folder: install a copy of the runtime there"),
            ));
        }
    }
    let mut files = BTreeMap::new();
    let mut total = 0;
    if let Err(e) = walk(&dir, &dir, "", &mut files, &mut total, RUNTIME_FOLDER) {
        return Ok(invalid(dir, e));
    }
    // A package extending a built-in runs, is scanned, folded and approved
    // as the layered result.
    let files = match crate::runtimes::layered(reference, &files) {
        Ok(Some(l)) => l,
        Ok(None) => files,
        Err(e) => return Ok(invalid_snapshot(dir, path.clone(), e)),
    };
    let (manifest, mut invalid_msg, mut warnings) =
        match crate::runtimes::check_package(reference, &files) {
            Ok(m) => (Some(m), None, Vec::new()),
            Err(e) => (None, Some(e), Vec::new()),
        };
    let none = WidgetCsp::default();
    let digest = digest(&files, manifest.as_ref().map_or(&none, |m| &m.origins));
    if let Some(m) = &manifest {
        let vendored: std::collections::BTreeSet<String> = m.vendored_files();
        let report = crate::runtimes::scan::scan(&files, &vendored, m.capabilities.wasm);
        let line =
            |f: &crate::runtimes::scan::Finding| format!("{}:{}: {}", f.file, f.line, f.message);
        if let Some(first) = report.errors.first() {
            invalid_msg = Some(format!("runtime {reference}: {}", line(first)));
        }
        warnings = report.warnings.iter().map(line).collect();
    }
    let manifest = if invalid_msg.is_some() {
        None
    } else {
        manifest
    };
    Ok(RuntimeSnapshot {
        dir,
        path,
        files,
        digest,
        manifest,
        invalid: invalid_msg,
        warnings,
    })
}

/// An html folder read once: confined to the project (no symlink out, no
/// parent escape), every file hashed with the origins its `widget.json`
/// and `macro_origins` declare, checked again here. `Err` when the folder
/// is not there, lies outside the project or is the project itself.
fn snapshot_html(
    cx: &Core,
    root_id: &str,
    reference: &str,
    folder: &str,
    macro_origins: &WidgetCsp,
) -> Result<RuntimeSnapshot, String> {
    let root = crate::fs::session_root(cx, root_id)?;
    if std::fs::symlink_metadata(root.join(folder)).is_err() {
        return Err(not_installed(reference));
    }
    let dir = crate::fs::resolve_in(cx, root_id, folder)
        .map_err(|e| format!("runtime {reference}: {e}"))?;
    if !dir.is_dir() {
        return Err(not_installed(reference));
    }
    let path = Utf8UnixPathBuf::from(rel_key(&root, &dir)?);
    if path == "." {
        return Err(format!(
            "runtime {reference}: the project itself is not an html folder"
        ));
    }
    let invalid = |e: String| {
        invalid_snapshot(
            dir.clone(),
            path.clone(),
            format!("runtime {reference}: {e}"),
        )
    };
    let mut files = BTreeMap::new();
    let mut total = 0;
    if let Err(e) = walk(&dir, &dir, "", &mut files, &mut total, HTML_FOLDER) {
        return Ok(invalid(e));
    }
    let declared = match files.get(crate::widgets::BUNDLE_MANIFEST) {
        Some(bytes) => {
            let Ok(text) = std::str::from_utf8(bytes) else {
                return Ok(invalid(format!(
                    "{} is not UTF-8",
                    crate::widgets::BUNDLE_MANIFEST
                )));
            };
            match crate::runtimes::origins::manifest_csp(reference, text) {
                Ok(c) => c.unwrap_or_default(),
                Err(e) => return Ok(invalid_snapshot(dir, path, e)),
            }
        }
        None => WidgetCsp::default(),
    };
    let origins = match crate::runtimes::origins::declared_origins(
        &format!("runtime {reference}"),
        &declared,
        macro_origins,
    ) {
        Ok(o) => normalized(&o),
        Err(e) => return Ok(invalid_snapshot(dir, path, e)),
    };
    let digest = digest(&files, &origins);
    match crate::runtimes::anonymous(folder, &files, origins) {
        Ok(m) => Ok(RuntimeSnapshot {
            dir,
            path,
            files,
            digest,
            manifest: Some(m),
            invalid: None,
            warnings: Vec::new(),
        }),
        Err(e) => Ok(invalid_snapshot(dir, path, e)),
    }
}

/// A runtime package judged on one snapshot: `status` is `None` when the
/// package is invalid (never judged, never approvable).
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeChecked {
    pub status: Option<WidgetApprovalStatus>,
    pub snapshot: RuntimeSnapshot,
}

fn vendored_ids(m: &RuntimeManifest) -> Vec<VendoredId> {
    let mut v: Vec<VendoredId> = m
        .vendored
        .iter()
        .map(|v| VendoredId {
            name: v.name.clone(),
            version: v.version.clone(),
            license: v.license.clone(),
        })
        .collect();
    v.sort();
    v
}

fn runtime_info(
    reference: &str,
    m: &RuntimeManifest,
    widgets: &[String],
    warnings: &[String],
) -> RuntimeInfo {
    RuntimeInfo {
        reference: reference.to_string(),
        version: m.version.clone(),
        title: m.title.clone(),
        description: m.description.clone(),
        authors: m.authors.clone(),
        license: m.license.clone(),
        vendored: vendored_ids(m),
        webgl: m.capabilities.webgl,
        players: m
            .capabilities
            .players
            .iter()
            .map(|p| p.name().to_string())
            .collect(),
        widgets: widgets.to_vec(),
        warnings: warnings.to_vec(),
    }
}

const RUNTIME_WHAT_HAPPENS: &str = "Nothing ran: the app shows the runtime's widgets as posters until the user approves it. An export still ships them live, except a runtime the user revoked, whose widgets export as posters. The compile and the PDF are not affected.";

/// The verdict on a valid runtime package against a project's store, one
/// row of the contract's table per arm. Pure.
fn judge_runtime(
    store: &Approvals,
    reference: &str,
    snap: &RuntimeSnapshot,
    m: &RuntimeManifest,
    widgets: &[String],
) -> WidgetApprovalStatus {
    let auto = store.auto_approve;
    let info = runtime_info(reference, m, widgets, &snap.warnings);
    let first = widgets.first().cloned().unwrap_or_default();
    let rec = store.runtimes.get(reference);
    let approved = |via: ApprovedVia| {
        WidgetApprovalStatus::Approved(WidgetApproved {
            widget: first.clone(),
            path: snap.path.clone(),
            digest: snap.digest.clone(),
            via,
            declared_origins: m.origins.clone(),
            approved_digest: rec
                .filter(|r| r.digest != snap.digest)
                .map(|r| r.digest.clone()),
            auto_approve: auto,
            runtime: Box::new(info.clone()),
        })
    };
    let need = |cause: WidgetApprovalCause| {
        let ask = format!(
            "Ask the user to open {PANEL} in Maleficium, review the runtime and click Approve. Until then the app shows its widgets as posters."
        );
        let message = match cause {
            WidgetApprovalCause::NeverApproved => format!(
                "Runtime '{reference}' (used by {}) has not been approved in this project. {ask}",
                widgets.join(", ")
            ),
            WidgetApprovalCause::LicenseOrVendoredChanged => format!(
                "Runtime '{reference}' changed its licence or vendored libraries since the user approved it; that always needs the user, even with auto-approval on. {ask}"
            ),
            WidgetApprovalCause::Revoked => format!(
                "The user revoked runtime '{reference}' in this project. Only the user can approve it again, in {PANEL}."
            ),
            WidgetApprovalCause::DeclaredOriginsChanged => format!(
                "Runtime '{reference}' now declares network origins its approval did not cover ({}); that always needs the user's approval, even with auto-approval on. {ask}",
                origin_list(&m.origins)
            ),
            WidgetApprovalCause::ChangedSinceApproval => format!(
                "Runtime '{reference}' changed since the user approved it, so it needs approval again. {ask}"
            ),
        };
        let approval = rec.filter(|r| r.decision == RuntimeDecision::Approved);
        WidgetApprovalStatus::ApprovalRequired(ApprovalRequired {
            widget: first.clone(),
            path: snap.path.clone(),
            digest: snap.digest.clone(),
            cause,
            declared_origins: m.origins.clone(),
            approved_digest: approval.map(|r| r.digest.clone()),
            approved_origins: approval.map(|r| r.origins.clone()),
            auto_approve: auto,
            panel: PANEL.to_string(),
            what_happens: RUNTIME_WHAT_HAPPENS.to_string(),
            user_action: format!(
                "In Maleficium open {PANEL}, find runtime '{reference}', review its files, and click Approve."
            ),
            agent_must_not: agent_must_not("runtime"),
            message,
            runtime: Box::new(info.clone()),
        })
    };
    match rec {
        None => need(WidgetApprovalCause::NeverApproved),
        Some(r) if r.decision == RuntimeDecision::Revoked => need(WidgetApprovalCause::Revoked),
        Some(r) if r.digest == snap.digest => approved(ApprovedVia::User),
        Some(r) if r.license != m.license || r.vendored != vendored_ids(m) => {
            need(WidgetApprovalCause::LicenseOrVendoredChanged)
        }
        Some(r) if widens(&m.origins, &r.origins) => {
            need(WidgetApprovalCause::DeclaredOriginsChanged)
        }
        Some(_) if auto => approved(ApprovedVia::Auto),
        Some(_) => need(WidgetApprovalCause::ChangedSinceApproval),
    }
}

/// The widgets of a document that use one runtime, in document order, and
/// the origins their own `framedomains=`/`resourcedomains=` declare (an
/// html folder's widgets only: a package's options are its own).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Users {
    pub widgets: Vec<String>,
    pub origins: WidgetCsp,
}

/// The custom runtimes `list` uses, by ref, with their [`Users`].
pub fn runtime_users(list: &[Widget]) -> BTreeMap<String, Users> {
    let mut out: BTreeMap<String, Users> = BTreeMap::new();
    for w in list.iter().filter(|w| w.kind == WidgetType::Custom) {
        let Some(r) = &w.runtime else { continue };
        let u = out.entry(r.clone()).or_default();
        u.widgets.push(w.id.clone());
        if crate::runtimes::html_folder(r).is_some() {
            let o = crate::runtimes::origins::option_origins(&w.options);
            u.origins.resource_domains.extend(o.resource_domains);
            u.origins.frame_domains.extend(o.frame_domains);
        }
    }
    for u in out.values_mut() {
        u.origins = normalized(&u.origins);
    }
    out
}

/// A runtime the document uses, and its [`Users`].
fn runtime_in(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    reference: &str,
) -> Result<Users, String> {
    let list = crate::widgets::widgets(cx, root_id, main_rel)?;
    runtime_users(&list.widgets)
        .remove(reference)
        .ok_or_else(|| format!("{main_rel} uses no runtime {reference}"))
}

/// A snapshot's package, or why it cannot be decided on.
fn valid_package<'a>(
    reference: &str,
    snap: &'a RuntimeSnapshot,
) -> Result<&'a RuntimeManifest, String> {
    snap.manifest.as_ref().ok_or_else(|| {
        let reason = snap.invalid.as_deref().unwrap_or("");
        let reason = reason
            .strip_prefix(&format!("runtime {reference}: "))
            .unwrap_or(reason);
        format!("runtime {reference} is not valid ({reason}); fix it before approving it")
    })
}

/// The app's user actions on the approvals: review, decide, forget,
/// auto-approval. No MCP tool and no shared-contract operation reach it.
pub struct Writer<'a>(pub &'a Core);

impl Writer<'_> {
    /// Approve or revoke runtime `p.runtime` of `p.main_rel` at `p.digest`,
    /// the digest the user reviewed. Refused when the document uses no such
    /// runtime, the package is missing or invalid, or it no longer hashes to
    /// the digest (a revocation too).
    pub fn decide(&self, p: &RuntimeDecisionParams) -> Result<WidgetApprovalStatus, String> {
        let cx = self.0;
        let store = cx.approvals();
        let r = &p.runtime;
        let root = crate::fs::session_root(cx, &p.root_id)?;
        let users = runtime_in(cx, &p.root_id, Utf8UnixPath::new(&p.main_rel), r)?;
        let _w = store.lock()?;
        let snap = match snapshot_runtime(cx, &p.root_id, r, &users.origins) {
            Ok(s) => s,
            Err(e) => {
                let reason = e.strip_prefix(&format!("runtime {r}: ")).unwrap_or(&e);
                return Err(format!(
                    "runtime {r} is not valid ({reason}); fix it before approving it"
                ));
            }
        };
        let m = valid_package(r, &snap)?;
        if snap.digest != p.digest {
            return Err(format!(
                "runtime {r} changed since it was shown for review (now {}): review it again",
                &snap.digest[..12]
            ));
        }
        let (mut approvals, _) = store.load(&root);
        let files = store.put_blobs(&root, &snap.files)?;
        approvals.runtimes.insert(
            r.clone(),
            RuntimeRecord {
                decision: p.decision,
                digest: snap.digest.clone(),
                license: m.license.clone(),
                vendored: vendored_ids(m),
                origins: m.origins.clone(),
                files,
                decided_at: crate::eventlog::now_ms(),
            },
        );
        store.save(&root, &approvals)?;
        Ok(judge_runtime(&approvals, r, &snap, m, &users.widgets))
    }

    /// Drop the user's decision on runtime `p.runtime`, a revocation
    /// included: it asks again as never approved.
    pub fn forget(&self, p: &RuntimeForgetParams) -> Result<(), String> {
        let store = self.0.approvals();
        let root = crate::fs::session_root(self.0, &p.root_id)?;
        let _w = store.lock()?;
        let (mut approvals, _) = store.load(&root);
        if approvals.runtimes.remove(&p.runtime).is_some() {
            store.save(&root, &approvals)?;
        }
        Ok(())
    }

    /// Turn the project's auto-approval on or off.
    pub fn set_auto(&self, p: &WidgetAutoApproveParams) -> Result<bool, String> {
        let store = self.0.approvals();
        let root = crate::fs::session_root(self.0, &p.root_id)?;
        let _w = store.lock()?;
        let (mut approvals, _) = store.load(&root);
        approvals.auto_approve = p.on;
        store.save(&root, &approvals)?;
        Ok(p.on)
    }

    /// Runtime `reference`'s state and its files against the content of
    /// the user's last decision, for the user to review before deciding.
    pub fn review(
        &self,
        root_id: &str,
        main_rel: &Utf8UnixPath,
        reference: &str,
    ) -> Result<RuntimeReview, String> {
        let cx = self.0;
        let store = cx.approvals();
        let root = crate::fs::session_root(cx, root_id)?;
        let users = runtime_in(cx, root_id, main_rel, reference)?;
        let snap = snapshot_runtime(cx, root_id, reference, &users.origins)?;
        let m = valid_package(reference, &snap)?;
        let (approvals, _) = store.load(&root);
        let status = judge_runtime(&approvals, reference, &snap, m, &users.widgets);
        let decided = approvals
            .runtimes
            .get(reference)
            .map(|r| r.files.clone())
            .unwrap_or_default();
        Ok(RuntimeReview {
            status,
            files: diff_files(store, &root, &snap.files, &decided),
        })
    }
}

// ---- events ---------------------------------------------------------------

fn bus(kind: EventKind, actor: Actor, message: String, event: AppEvent) -> BusEvent {
    BusEvent {
        at: crate::eventlog::now_ms(),
        scope: EventScope::App,
        kind,
        actor,
        message,
        event,
    }
}

/// The user changed the project's auto-approval.
pub fn auto_event(root_id: &str, on: bool) -> BusEvent {
    bus(
        EventKind::Info,
        Actor::User,
        format!("widget auto-approval {}", if on { "on" } else { "off" }),
        AppEvent::WidgetsAutoApprove {
            root_id: root_id.to_string(),
            on,
        },
    )
}

/// A compile or an export found a runtime waiting for the user: the window
/// refreshes its count of waiting runtimes from this.
pub fn approval_required_event(root_id: &str, r: &ApprovalRequired, actor: Actor) -> BusEvent {
    bus(
        EventKind::Warn,
        actor,
        format!("runtime {} needs approval", r.runtime.reference),
        AppEvent::RuntimeApprovalRequired {
            root_id: root_id.to_string(),
            runtime: r.runtime.reference.clone(),
            digest: r.digest.clone(),
            cause: r.cause,
            widgets: r.runtime.widgets.clone(),
        },
    )
}

/// The user approved or revoked a custom runtime.
pub fn runtime_decided_event(root_id: &str, p: &RuntimeDecisionParams) -> BusEvent {
    let verb = match p.decision {
        RuntimeDecision::Approved => "approved",
        RuntimeDecision::Revoked => "revoked",
    };
    bus(
        EventKind::Info,
        Actor::User,
        format!("{verb} runtime {}", p.runtime),
        AppEvent::RuntimeDecided {
            root_id: root_id.to_string(),
            runtime: p.runtime.clone(),
            digest: p.digest.clone(),
            decision: p.decision,
        },
    )
}

/// The user dropped their decision on a custom runtime.
pub fn runtime_forgotten_event(p: &RuntimeForgetParams) -> BusEvent {
    bus(
        EventKind::Info,
        Actor::User,
        format!("forgot the decision on runtime {}", p.runtime),
        AppEvent::RuntimeForgotten {
            root_id: p.root_id.clone(),
            runtime: p.runtime.clone(),
        },
    )
}

/// A widget no longer matches its approved digest; `None` otherwise.
/// Observed by whoever checked (`actor`), so the log shows who saw it.
pub fn digest_changed_event(
    root_id: &str,
    s: &WidgetApprovalStatus,
    actor: Actor,
) -> Option<BusEvent> {
    let (path, widget, approved, digest, cause, auto) = match s {
        WidgetApprovalStatus::Approved(a) => (
            &a.path,
            &a.widget,
            a.approved_digest.as_ref()?,
            &a.digest,
            WidgetApprovalCause::ChangedSinceApproval,
            true,
        ),
        WidgetApprovalStatus::ApprovalRequired(r) => match r.cause {
            WidgetApprovalCause::ChangedSinceApproval
            | WidgetApprovalCause::DeclaredOriginsChanged
            | WidgetApprovalCause::LicenseOrVendoredChanged => (
                &r.path,
                &r.widget,
                r.approved_digest.as_ref()?,
                &r.digest,
                r.cause,
                false,
            ),
            _ => return None,
        },
    };
    Some(bus(
        EventKind::Warn,
        actor,
        format!("widget {widget} changed since its approval"),
        AppEvent::WidgetDigestChanged {
            root_id: root_id.to_string(),
            path: path.clone(),
            widget: widget.clone(),
            approved_digest: approved.clone(),
            digest: digest.clone(),
            cause,
            auto_approved: auto,
        },
    ))
}

#[cfg(test)]
mod tests;
