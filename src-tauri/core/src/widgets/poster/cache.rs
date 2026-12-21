//! The project's poster cache: `.maleficium/` in the main file's folder,
//! written by a compile (the user's explicit action).
//!
//! ```text
//! .maleficium/README.md             what the folder is (written once)
//! .maleficium/posters/<sha256>.png  one auto-poster per widget state
//! .maleficium/posters/<job>.map     widget id -> poster, read by the package
//! ```
//!
//! A poster's name is [`poster_key`]: a hash of the widget's runtime (and
//! the runtime document's bytes), its canonical options, its source files'
//! bytes, the poster theme and [`RENDERER_VERSION`]. Nothing about where
//! the widget sits on the page enters it, so a poster replacing its
//! placeholder can never make the key move.
//!
//! A compile runs a pass before the engine and again after it
//! ([`crate::papers::prepare`]). [`poster_pass`] reads the last compile's
//! widget list (the document is never pre-scanned), renders the
//! auto-posters it lacks in the poster child ([`render`]), and writes the
//! map; the package then typesets each mapped poster, or a placeholder. A
//! widget new in this compile is only known once the engine has written its
//! widget list, so after the engine the pass runs again and, when it
//! rendered a poster or changed the map, the engine runs once more: the pdf
//! it hands back shows the new widget's poster, not a placeholder.
//! [`after_compile`] rewrites the map from the new widget list and collects
//! garbage: posters no widget uses go, then the oldest beyond the byte cap.
//!
//! Each map entry carries the widget's sidecar record (runtime, sources,
//! options as the package wrote them); the package uses a poster only when
//! the record it is about to write matches, so an edited widget shows its
//! placeholder until its new poster exists, never a stale one.
//!
//! A custom widget (author code) takes part only while the user's approval
//! covers its runtime: its key is made from the runtime's digest, so any
//! edit names a poster that does not exist yet, and an unapproved, revoked
//! or changed runtime's widget gets no map entry at all, cached file or
//! not. Its jobs are built from the snapshot judged here (see
//! [`super::jobs`]), so what runs is what was approved.

use super::{
    PosterCause, PosterError, PosterJob, PosterReply, PosterSource, poster_source, read_sources,
};
use crate::Core;
use crate::bundle::fold;
use crate::proc::{self, CancelToken, ChildSpec, Ended, Stream};
use crate::theme::Theme;
use crate::widget_approval::{
    self, ApprovalRequired, RuntimeSnapshot, Users, WidgetApprovalStatus,
};
use crate::widgets::{Widget, WidgetType, read};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use typed_path::Utf8UnixPath;

/// The project folder the app owns, beside the main file.
pub const CACHE_DIR: &str = ".maleficium";
/// The posters and maps, inside [`CACHE_DIR`].
pub const POSTERS_DIR: &str = "posters";
/// Bump whenever the renderer changes what a poster looks like for the
/// same widget: every cached poster then renders again. The widget policy
/// is part of every custom key, so a policy change moves them without a
/// bump.
pub const RENDERER_VERSION: u32 = 3;
/// The cache's byte cap when [`CAP_ENV`] does not set one.
pub const DEFAULT_CAP_BYTES: u64 = 100 * 1024 * 1024;
/// Overrides the byte cap, in MiB.
pub const CAP_ENV: &str = "MALEFICIUM_POSTER_CACHE_MIB";

const README_NAME: &str = "README.md";
const MAP_EXT: &str = "map";
/// Process start and window setup on top of the per-render limits.
const PROCESS_SLACK_MS: u64 = 20_000;
/// The poster child's webview data, inside the session's cache dir.
const WEBVIEW_DIR: &str = "poster-webview";

/// The byte cap: [`CAP_ENV`] in MiB, or [`DEFAULT_CAP_BYTES`].
pub fn cap_bytes() -> u64 {
    std::env::var(CAP_ENV)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(DEFAULT_CAP_BYTES, |mib| mib.saturating_mul(1024 * 1024))
}

/// One source as the key sees it: role key, path, bytes.
pub(crate) type KeySource = (String, String, Vec<u8>);

fn feed(h: &mut Sha256, field: &[u8]) {
    h.update((field.len() as u64).to_le_bytes());
    h.update(field);
}

/// The key of one widget state, as lowercase sha256 hex. Every field is
/// length-prefixed; options are sorted; sources keep their role order.
pub(crate) fn digest(
    kind: &str,
    runtime: &str,
    runtime_doc: &str,
    options: &[(String, String)],
    sources: &[KeySource],
    tokens: &str,
) -> String {
    let mut h = Sha256::new();
    feed(&mut h, b"maleficium-poster");
    feed(&mut h, &RENDERER_VERSION.to_le_bytes());
    feed(&mut h, kind.as_bytes());
    feed(&mut h, runtime.as_bytes());
    feed(&mut h, &Sha256::digest(runtime_doc.as_bytes()));
    let mut opts: Vec<&(String, String)> = options.iter().collect();
    opts.sort();
    feed(&mut h, &(opts.len() as u64).to_le_bytes());
    for (k, v) in opts {
        feed(&mut h, k.as_bytes());
        feed(&mut h, v.as_bytes());
    }
    feed(&mut h, &(sources.len() as u64).to_le_bytes());
    for (key, path, bytes) in sources {
        feed(&mut h, key.as_bytes());
        feed(&mut h, path.as_bytes());
        feed(&mut h, &Sha256::digest(bytes));
    }
    feed(&mut h, tokens.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a widget's poster can come from the cache: never when the
/// document gives its own poster, and for a built-in only one the app
/// [renders](super::renders_poster). A custom widget's runtime decides once
/// it is judged (see [`keyed`]).
fn auto(w: &Widget) -> bool {
    let rendered = match w.kind {
        WidgetType::Builtin(b) => super::renders_poster(w, &b.manifest),
        WidgetType::Custom => true,
    };
    rendered && !matches!(poster_source(w, None), PosterSource::Explicit(_))
}

fn key_options(w: &Widget) -> Vec<(String, String)> {
    w.options
        .iter()
        .map(|o| (o.key.clone(), o.value.clone()))
        .collect()
}

fn key_tokens(theme: &Theme) -> String {
    let mut tokens: Vec<(String, String)> = super::poster_tokens(theme)
        .into_iter()
        .map(|(k, v)| (k, v.as_str().unwrap_or("").to_string()))
        .collect();
    tokens.sort();
    tokens
        .iter()
        .map(|(k, v)| format!("{k}:{v};"))
        .collect::<String>()
}

/// The cache key of one first-party runtime widget of `main_rel`'s last
/// compile.
pub fn poster_key(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    w: &Widget,
    theme: &Theme,
) -> Result<String, String> {
    let kind = match w.kind {
        WidgetType::Builtin(b) => b.manifest.name.as_str(),
        WidgetType::Custom => {
            return Err(format!(
                "widget {}: a custom widget's poster is keyed by its runtime digest",
                w.id
            ));
        }
    };
    let runtime = w.runtime.as_deref().unwrap_or("");
    let doc = crate::builtins::host(runtime)
        .ok_or_else(|| format!("widget {}: no {runtime} runtime in this build", w.id))?;
    let sources: Vec<KeySource> = read_sources(cx, root_id, main_rel, w)?
        .into_iter()
        .map(|(k, s, b)| (k, s.path.to_string(), b))
        .collect();
    Ok(digest(
        kind,
        runtime,
        doc,
        &key_options(w),
        &sources,
        &key_tokens(&w.theme_for(theme)),
    ))
}

/// The cache key material of a custom widget judged approved on `snap`:
/// the runtime's digest and ref, the bound sources and options, the poster
/// theme and the renderer version, with the widget policy standing in for
/// the runtime document. Any change names a poster that does not exist
/// yet.
fn custom_material(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    w: &Widget,
    theme: &Theme,
    snap: &RuntimeSnapshot,
    manifest: &crate::runtimes::RuntimeManifest,
) -> Result<String, String> {
    let reference = w.runtime.clone().unwrap_or_default();
    let bound = crate::runtimes::bind(w, manifest)?;
    let main_dir = crate::fs::main_dir(main_rel);
    let mut sources: Vec<KeySource> = vec![(
        "runtime".to_string(),
        reference.clone(),
        snap.digest.as_bytes().to_vec(),
    )];
    for (role, s) in &bound.sources {
        let path = crate::fs::resolve_in(cx, root_id, main_dir.join(&s.path).as_str())
            .map_err(|e| format!("widget {}: {}: {e}", w.id, s.path))?;
        let bytes = std::fs::read(&path)
            .map_err(|e| format!("widget {}: cannot read {}: {e}", w.id, s.path))?;
        sources.push((role.clone(), s.path.to_string(), bytes));
    }
    let options: Vec<(String, String)> = bound
        .options
        .iter()
        .map(|(k, v)| (k.clone(), v.to_string()))
        .collect();
    Ok(digest(
        "custom",
        &reference,
        &fold::widget_policy(None),
        &options,
        &sources,
        &key_tokens(&w.theme_for(theme)),
    ))
}

/// How a widget stands with the cache.
pub(crate) enum Keyed {
    /// Its poster's key, and for a custom widget the runtime snapshot judged
    /// approved, which the key was made from and its jobs run.
    Key(String, Option<Box<RuntimeSnapshot>>),
    /// A custom widget whose runtime the user has not approved: no key, no
    /// poster.
    Approval(Box<ApprovalRequired>),
    /// A custom widget whose runtime crops its poster from the PDF: nothing
    /// to render.
    Cropped,
    /// A custom widget whose runtime takes its poster from the document,
    /// which gives none and names no moment: why it has no poster.
    NeedsPoster(String),
}

/// `users` is [`widget_approval::runtime_users`] of the paper's widgets.
pub(crate) fn keyed(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    w: &Widget,
    theme: &Theme,
    users: &BTreeMap<String, Users>,
) -> Result<Keyed, String> {
    if w.kind == WidgetType::Custom {
        return custom_keyed(cx, root_id, main_rel, w, theme, users);
    }
    poster_key(cx, root_id, main_rel, w, theme).map(|k| Keyed::Key(k, None))
}

/// A custom widget's standing: judged on one snapshot of its runtime
/// package, keyed only while the verdict is approved (approved at this
/// digest, or an auto-covered change). Anything else gets no map entry.
fn custom_keyed(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    w: &Widget,
    theme: &Theme,
    users: &BTreeMap<String, Users>,
) -> Result<Keyed, String> {
    let reference = w.runtime.clone().unwrap_or_default();
    let users = users.get(&reference).cloned().unwrap_or_default();
    let checked = widget_approval::Reader(cx).check(root_id, &reference, &users)?;
    let approved = matches!(checked.status, Some(WidgetApprovalStatus::Approved(_)));
    if !approved {
        return Ok(match checked.status {
            Some(WidgetApprovalStatus::ApprovalRequired(r)) => Keyed::Approval(Box::new(r)),
            _ => {
                let reason = checked
                    .snapshot
                    .invalid
                    .clone()
                    .unwrap_or_else(|| format!("runtime {reference} cannot be judged"));
                return Err(format!("widget {}: {reason}", w.id));
            }
        });
    }
    let snap = checked.snapshot;
    let manifest = snap.manifest.as_ref().ok_or_else(|| {
        snap.invalid
            .clone()
            .unwrap_or_else(|| format!("runtime {reference} is not valid"))
    })?;
    if !super::renders_poster(w, manifest) {
        return Ok(match super::unrendered(w, &reference, manifest) {
            Err(why) if manifest.poster == crate::runtimes::PosterStrategy::Author => {
                Keyed::NeedsPoster(why)
            }
            _ => Keyed::Cropped,
        });
    }
    let key = custom_material(cx, root_id, main_rel, w, theme, &snap, manifest)?;
    Ok(Keyed::Key(key, Some(Box::new(snap))))
}

/// The compile line for a runtime that waits for the user.
pub fn approval_line(r: &ApprovalRequired) -> String {
    let cause = serde_json::to_value(r.cause)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    format!(
        "poster {}: approval_required ({cause}): {}",
        r.widget, r.message
    )
}

/// The custom runtimes of the last compile's widget list that wait for the
/// user's approval: the ones the window asks about. A runtime whose widgets
/// all give their own posters is asked about too: they still run when the
/// app renders them, and View > Widgets lists it as pending.
pub(crate) fn approvals_needed(
    cx: &Core,
    root_id: &str,
    paper: &crate::widgets::Paper,
) -> Vec<ApprovalRequired> {
    widget_approval::runtime_users(&paper.list().widgets)
        .iter()
        .filter_map(|(r, users)| {
            match widget_approval::Reader(cx)
                .check(root_id, r, users)
                .ok()?
                .status?
            {
                WidgetApprovalStatus::ApprovalRequired(q) => Some(q),
                WidgetApprovalStatus::Approved(_) => None,
            }
        })
        .collect()
}

/// The cache folders of one main file's folder.
#[derive(Debug, Clone)]
pub struct Cache {
    pub dir: PathBuf,
    pub posters: PathBuf,
}

impl Cache {
    pub fn at(main_dir: &Path) -> Self {
        let dir = main_dir.join(CACHE_DIR);
        Cache {
            posters: dir.join(POSTERS_DIR),
            dir,
        }
    }

    /// A poster's file.
    pub fn png(&self, key: &str) -> PathBuf {
        self.posters.join(format!("{key}.png"))
    }

    fn map(&self, job: &str) -> PathBuf {
        self.posters.join(format!("{job}.{MAP_EXT}"))
    }

    /// Both folders exist as real folders (not links).
    pub fn present(&self) -> bool {
        [&self.dir, &self.posters].iter().all(|d| real_dir(d))
    }

    /// Creates the folders. A link or a file in their place is refused: the
    /// cache only ever writes inside the project's own folders.
    pub fn ensure(&self) -> Result<(), String> {
        for d in [&self.dir, &self.posters] {
            match std::fs::symlink_metadata(d) {
                Ok(m) if m.file_type().is_dir() => {}
                Ok(_) => {
                    return Err(format!(
                        "{} is not a folder; the poster cache is not written",
                        d.display()
                    ));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(d)
                    .map_err(|e| format!("cannot create {}: {e}", d.display()))?,
                Err(e) => return Err(format!("cannot read {}: {e}", d.display())),
            }
        }
        Ok(())
    }
}

fn real_dir(d: &Path) -> bool {
    std::fs::symlink_metadata(d).is_ok_and(|m| m.file_type().is_dir())
}

/// What `.maleficium/README.md` says.
pub const README: &str = "# .maleficium

Maleficium writes this folder when it compiles a paper that uses
`maleficium-interactive.sty`. It holds auto-posters: still images that
stand in for interactive widgets without a `poster=` of their own.

- `posters/<sha256>.png` is one poster. Any change to the widget gives
  it a new name.
- `posters/<main>.map` tells the package which poster belongs to which
  widget of `<main>.tex`.

It is safe to delete. The next compile in Maleficium renders the posters
again.

You may commit it. Then the paper compiles with its posters anywhere the
package is installed, without Maleficium. Without the folder those
widgets show a placeholder box.

Each successful compile deletes posters the paper no longer uses. Past
100 MiB (or the size in MiB that MALEFICIUM_POSTER_CACHE_MIB sets), the
oldest unused posters go first.

Maleficium writes this README only when it is missing, so your edits stay.
";

/// Writes the README when it is missing; an existing one (edited or not)
/// is never replaced. True when it was written.
pub fn write_readme(c: &Cache) -> Result<bool, String> {
    let path = c.dir.join(README_NAME);
    if std::fs::symlink_metadata(&path).is_ok() {
        return Ok(false);
    }
    std::fs::write(&path, README)
        .map(|_| true)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// One map line's content: the widget, its sidecar record, its poster key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapEntry {
    pub id: String,
    pub guard: String,
    pub key: String,
}

/// Whether a record can ride inside a TeX argument and read back as the
/// same characters: no escapes, groups, comments, parameters or `^^`.
fn tex_safe(s: &str) -> bool {
    !s.chars()
        .any(|c| matches!(c, '\\' | '{' | '}' | '%' | '#' | '^') || c.is_control())
}

/// Every run of white space as one space: TeX folds them when it reads the
/// map, and the package folds the widget's own record the same way.
fn fold_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_whitespace() {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The map file the package inputs: one `\mfw@postermap{id}{record}{key}`
/// per widget whose poster exists.
pub fn map_text(main_file: &str, entries: &[MapEntry]) -> String {
    let mut out = format!(
        "% Maleficium poster map for {main_file}: written by the app before and after\n\
         % each compile, read by maleficium-interactive.sty. Safe to delete.\n\
         % \\mfw@postermap{{<widget id>}}{{<runtime>|<sources>|<options>}}{{<poster sha256>}}\n"
    );
    for e in entries {
        out.push_str(&format!(
            "\\mfw@postermap{{{}}}{{{}}}{{{}}}\n",
            e.id, e.guard, e.key
        ));
    }
    out
}

fn is_key(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// The entries of a map file; lines that do not parse are skipped.
pub fn parse_map(text: &str) -> Vec<MapEntry> {
    text.lines()
        .filter_map(|l| {
            let rest = l.strip_prefix("\\mfw@postermap{")?;
            let (id, rest) = rest.split_once("}{")?;
            let (guard, rest) = rest.split_once("}{")?;
            let key = rest.strip_suffix('}')?;
            is_key(key).then(|| MapEntry {
                id: id.to_string(),
                guard: guard.to_string(),
                key: key.to_string(),
            })
        })
        .collect()
}

/// Writes the map in one step, and only when its text changes.
fn write_map(c: &Cache, job: &str, main_file: &str, entries: &[MapEntry]) -> Result<(), String> {
    let path = c.map(job);
    let text = map_text(main_file, entries);
    if std::fs::read_to_string(&path).is_ok_and(|t| t == text) {
        return Ok(());
    }
    let tmp = path.with_extension("map.part");
    std::fs::write(&tmp, &text)
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| {
            // necro-allow rust/swallowed-error: best-effort cleanup; a leftover .part file is removed by the next cache sweep
            let _ = std::fs::remove_file(&tmp);
            format!("cannot write {}: {e}", path.display())
        })
}

/// What a garbage collection removed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Collected {
    /// Posters no map or current widget used.
    pub orphans: Vec<String>,
    /// Posters evicted, oldest first, to get under the cap.
    pub evicted: Vec<String>,
    /// Bytes left in the cache.
    pub bytes: u64,
}

/// Deletes posters that neither `keep` (the compiled main file's widgets)
/// nor another main file's map uses, leftover partial writes, and maps
/// whose main file is gone; then, while the cache is over `cap`, the
/// oldest posters outside `keep`. Only `<sha256>.png` files are touched.
pub fn collect(
    c: &Cache,
    main_dir: &Path,
    job: &str,
    keep: &BTreeSet<String>,
    cap: u64,
) -> Result<Collected, String> {
    if !c.present() {
        return Ok(Collected::default());
    }
    let mut used: BTreeSet<String> = keep.clone();
    let mut posters: Vec<(String, u64, std::time::SystemTime)> = Vec::new();
    let entries = std::fs::read_dir(&c.posters)
        .map_err(|e| format!("cannot list {}: {e}", c.posters.display()))?;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(m) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        if !m.file_type().is_file() {
            continue;
        }
        if name.ends_with(".part") {
            // necro-allow rust/swallowed-error: best-effort cleanup; a .part file that stays is retried on the next sweep
            let _ = std::fs::remove_file(e.path());
        } else if let Some(other) = name.strip_suffix(&format!(".{MAP_EXT}")) {
            if other == job {
                continue;
            }
            if main_dir.join(format!("{other}.tex")).is_file() {
                let text = std::fs::read_to_string(e.path()).unwrap_or_default();
                used.extend(parse_map(&text).into_iter().map(|m| m.key));
            } else {
                // necro-allow rust/swallowed-error: best-effort cleanup; an orphaned map that stays is retried on the next sweep
                let _ = std::fs::remove_file(e.path());
            }
        } else if let Some(key) = name.strip_suffix(".png").filter(|k| is_key(k)) {
            posters.push((
                key.to_string(),
                m.len(),
                m.modified().unwrap_or(std::time::UNIX_EPOCH),
            ));
        }
    }
    let mut out = Collected::default();
    posters.retain(|(key, _, _)| {
        if used.contains(key) {
            return true;
        }
        let gone = std::fs::remove_file(c.png(key)).is_ok();
        if gone {
            out.orphans.push(key.clone());
        }
        !gone
    });
    let mut total: u64 = posters.iter().map(|p| p.1).sum();
    let mut old: Vec<&(String, u64, std::time::SystemTime)> =
        posters.iter().filter(|p| !keep.contains(&p.0)).collect();
    old.sort_by_key(|p| (p.2, p.0.clone()));
    for (key, len, _) in old {
        if total <= cap {
            break;
        }
        if std::fs::remove_file(c.png(key)).is_ok() {
            total -= len;
            out.evicted.push(key.clone());
        }
    }
    out.orphans.sort();
    out.bytes = total;
    Ok(out)
}

/// A widget whose poster the cache provides.
struct Wanted<'w> {
    widget: &'w Widget,
    key: String,
    png: PathBuf,
    /// A custom widget's runtime snapshot, judged approved.
    judged: Option<Box<RuntimeSnapshot>>,
}

/// A widget the compile leaves with a placeholder, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NoPoster {
    pub(crate) widget: String,
    pub(crate) why: String,
}

impl NoPoster {
    /// `widget`'s placeholder for the reason `e`, which may start with
    /// `widget <id>: `.
    fn new(widget: &str, e: &str) -> Self {
        let why = e
            .strip_prefix(&format!("widget {widget}: "))
            .unwrap_or(e)
            .to_string();
        Self {
            widget: widget.to_string(),
            why,
        }
    }
}

/// The widgets the cache provides for, the runtimes that wait for the
/// user's approval (their widgets get no poster and no map entry), and the
/// widgets that cannot be keyed. `paper` is the compile's widget list and
/// the theme its posters are keyed by.
fn wanted<'w>(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    paper: (&'w [Widget], &Theme),
    c: &Cache,
    say: &mut dyn FnMut(String),
) -> (Vec<Wanted<'w>>, Vec<ApprovalRequired>, Vec<NoPoster>) {
    let mut want = Vec::new();
    let mut pending = Vec::new();
    let mut unkeyed = Vec::new();
    let (list, theme) = paper;
    let users = widget_approval::runtime_users(list);
    // A built-in that takes its poster from the document and has none.
    for w in list {
        if let WidgetType::Builtin(b) = w.kind
            && b.manifest.poster == crate::runtimes::PosterStrategy::Author
            && !matches!(poster_source(w, None), PosterSource::Explicit(_))
            && let Err(why) = super::unrendered(w, b.reference, &b.manifest)
        {
            unkeyed.push(NoPoster::new(&w.id, &why));
        }
    }
    for w in list.iter().filter(|w| auto(w)) {
        match keyed(cx, root_id, main_rel, w, theme, &users) {
            Ok(Keyed::Key(key, judged)) => want.push(Wanted {
                widget: w,
                png: c.png(&key),
                key,
                judged,
            }),
            Ok(Keyed::Approval(r)) => pending.push(*r),
            Ok(Keyed::Cropped) => {}
            Ok(Keyed::NeedsPoster(why)) => unkeyed.push(NoPoster::new(&w.id, &why)),
            Err(e) => {
                say(format!("poster {}: {e}", w.id));
                unkeyed.push(NoPoster::new(&w.id, &e));
            }
        }
    }
    (want, pending, unkeyed)
}

/// The map entries of the wanted widgets whose poster exists, and those
/// whose record TeX would misread (they keep the placeholder).
fn entries(
    want: &[Wanted],
    guards: &BTreeMap<String, String>,
    say: &mut dyn FnMut(String),
) -> (Vec<MapEntry>, Vec<NoPoster>) {
    let mut unsafe_records = Vec::new();
    let map = want
        .iter()
        .filter(|w| w.png.is_file())
        .filter_map(|w| {
            let guard = guards.get(&w.widget.id)?;
            if !tex_safe(guard) || !tex_safe(&w.widget.id) {
                let why = "its record holds characters TeX would read differently";
                say(format!(
                    "poster {}: {why}; it keeps the placeholder",
                    w.widget.id
                ));
                unsafe_records.push(NoPoster::new(&w.widget.id, why));
                return None;
            }
            Some(MapEntry {
                id: w.widget.id.clone(),
                guard: fold_spaces(guard),
                key: w.key.clone(),
            })
        })
        .collect();
    (map, unsafe_records)
}

fn job_of(main_file: &str) -> &str {
    main_file.strip_suffix(".tex").unwrap_or(main_file)
}

/// What one poster pass did: how many posters it rendered, whether the map
/// it wrote names other posters than the map the engine last read, and the
/// widgets it left with a placeholder (not those waiting for approval).
#[derive(Debug, Default)]
pub(crate) struct PosterPass {
    pub(crate) rendered: usize,
    pub(crate) map_changed: bool,
    pub(crate) failed: Vec<NoPoster>,
}

/// Renders the posters the last compile's widgets lack and writes the map.
/// Does nothing before a first compile (no widget list), and creates the
/// cache only when a widget needs it. Never fails the compile: problems,
/// and runtimes waiting for approval (each as an `approval_required`
/// line), are reported through `say`. The poster child dies on `cancel`,
/// and a cancelled pass reports nothing rendered and the map unchanged.
/// A widget whose `poster=` named no file is left out of `failed`:
/// [`crate::papers::diagnostics`] warns of it.
pub(crate) fn poster_pass(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    cancel: &CancelToken,
    say: &mut dyn FnMut(String),
) -> PosterPass {
    let Ok(paper) = read(cx, root_id, main_rel) else {
        return PosterPass::default();
    };
    let mut pass = pass_over(cx, root_id, main_rel, &paper, cancel, say);
    let lost = |id: &str| {
        paper
            .widgets
            .iter()
            .any(|w| w.id == id && w.lost_poster.is_some())
    };
    pass.failed.retain(|n| !lost(&n.widget));
    pass
}

fn pass_over(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    paper: &crate::widgets::Paper,
    cancel: &CancelToken,
    say: &mut dyn FnMut(String),
) -> PosterPass {
    let (list, theme) = (paper.list(), &paper.theme);
    let Ok(o) = crate::outputs::outputs_of(cx, root_id, main_rel) else {
        return PosterPass::default();
    };
    let c = Cache::at(&o.dir);
    let (want, pending, mut failed) =
        wanted(cx, root_id, main_rel, (&list.widgets, theme), &c, say);
    for r in &pending {
        say(approval_line(r));
    }
    if want.is_empty() && !c.present() {
        return PosterPass {
            failed,
            ..PosterPass::default()
        };
    }
    if let Err(e) = c.ensure() {
        say(format!("posters: {e}"));
        failed.extend(
            want.iter()
                .map(|w| NoPoster::new(&w.widget.id, &format!("the poster cache: {e}"))),
        );
        return PosterPass {
            failed,
            ..PosterPass::default()
        };
    }
    if let Err(e) = write_readme(&c) {
        say(format!("posters: {e}"));
    }
    let missing: Vec<&Wanted> = want
        .iter()
        .filter(|w| poster_source(w.widget, Some(&w.png)) == PosterSource::Placeholder)
        .collect();
    if missing.len() > 1 {
        say(format!("rendering {} posters", missing.len()));
    }
    let (rendered, unrendered) = if missing.is_empty() {
        (0, Vec::new())
    } else {
        render_missing(
            cx,
            (root_id, main_rel, theme),
            &o.dir,
            &missing,
            cancel,
            say,
        )
    };
    // A cancelled poster phase renders no second engine run, even when some
    // posters finished before the cancel.
    if cancel.is_cancelled() {
        return PosterPass::default();
    }
    let (map, unsafe_records) = entries(&want, &paper.guards, say);
    failed.extend(unrendered);
    failed.extend(unsafe_records);
    let job = job_of(&o.main_file);
    let read_last = parse_map(&std::fs::read_to_string(c.map(job)).unwrap_or_default());
    if let Err(e) = write_map(&c, job, &o.main_file, &map) {
        say(format!("posters: {e}"));
    }
    let waiting = if pending.is_empty() {
        String::new()
    } else {
        format!(", {} awaiting approval", pending.len())
    };
    say(format!(
        "posters: {} cached, {rendered} rendered, {} placeholder{waiting}",
        want.len() - missing.len(),
        want.len() - map.len()
    ));
    PosterPass {
        rendered,
        map_changed: read_last != map,
        failed,
    }
}

/// After a successful compile: rewrite the map from the new widget list
/// and collect garbage. Does nothing when the cache does not exist.
pub(crate) fn after_compile(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    paper: &crate::widgets::Paper,
    say: &mut dyn FnMut(String),
) {
    let Ok(o) = crate::outputs::outputs_of(cx, root_id, main_rel) else {
        return;
    };
    let c = Cache::at(&o.dir);
    if !c.present() {
        return;
    }
    let (list, theme) = (paper.list(), &paper.theme);
    let (want, _, _) = wanted(cx, root_id, main_rel, (&list.widgets, theme), &c, say);
    let (map, _) = entries(&want, &paper.guards, say);
    let job = job_of(&o.main_file);
    if let Err(e) = write_map(&c, job, &o.main_file, &map) {
        say(format!("posters: {e}"));
    }
    let keep: BTreeSet<String> = want.iter().map(|w| w.key.clone()).collect();
    let cap = cap_bytes();
    match collect(&c, &o.dir, job, &keep, cap) {
        Ok(g) => {
            if !g.orphans.is_empty() || !g.evicted.is_empty() {
                say(format!(
                    "posters: removed {} unused, {} over the cap",
                    g.orphans.len(),
                    g.evicted.len()
                ));
            }
            if g.bytes > cap {
                say(format!(
                    "posters: this paper's posters alone ({} bytes) exceed the cache cap ({cap} bytes)",
                    g.bytes
                ));
            }
        }
        Err(e) => say(format!("posters: {e}")),
    }
}

/// The poster file of a widget the cache provides, when it exists: for the
/// bundle export and anything else that wants the PDF's picture. A custom
/// widget's only while its runtime is approved as it is now.
pub fn cached_poster(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    w: &Widget,
    theme: &Theme,
    users: &BTreeMap<String, Users>,
) -> Option<PathBuf> {
    if !auto(w) {
        return None;
    }
    let Keyed::Key(key, _) = keyed(cx, root_id, main_rel, w, theme, users).ok()? else {
        return None;
    };
    let o = crate::outputs::outputs_of(cx, root_id, main_rel).ok()?;
    let c = Cache::at(&o.dir);
    let png = c.png(&key);
    (c.present() && png.is_file()).then_some(png)
}

/// The map's key for one widget id, when the map names it.
pub(crate) fn map_key_for(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    widget_id: &str,
) -> Option<String> {
    let o = crate::outputs::outputs_of(cx, root_id, main_rel).ok()?;
    let c = Cache::at(&o.dir);
    let text = std::fs::read_to_string(c.map(job_of(&o.main_file))).ok()?;
    parse_map(&text)
        .into_iter()
        .find(|e| e.id == widget_id)
        .map(|e| e.key)
}

/// The current cache key of a custom widget, or None when it has none
/// (an explicit poster, an unapproved runtime, a missing or invalid
/// package, or a bind error).
pub(crate) fn custom_key_now(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    w: &Widget,
    theme: &Theme,
    users: &BTreeMap<String, Users>,
) -> Option<(String, String)> {
    if !auto(w) {
        return None;
    }
    let Keyed::Key(key, Some(snap)) = custom_keyed(cx, root_id, main_rel, w, theme, users).ok()?
    else {
        return None;
    };
    Some((key, snap.digest))
}

/// What a render on a host with no display says, on every path that hits
/// the gate: what it needs, what still works, and what to do instead.
pub const NO_DISPLAY: &str = "the poster renderer needs a desktop session: this host has no DISPLAY or WAYLAND_DISPLAY (on Linux the renderer is a WebKitGTK window; a virtual display works too, e.g. run the app or server under xvfb-run). Nothing else depends on it: validate still checks the runtime, and the widget still exports live, with a placeholder where its poster would be. Instead: validate the package, install it, and ask the user to render or approve it in the app (View > Widgets)";

/// Whether a window can open here. Linux needs a display server; the
/// poster child answers every job with [`NO_DISPLAY`] without one.
pub fn display_available() -> bool {
    if cfg!(target_os = "linux") {
        ["DISPLAY", "WAYLAND_DISPLAY"]
            .iter()
            .any(|v| std::env::var_os(v).is_some_and(|s| !s.is_empty()))
    } else {
        true
    }
}

/// The paper a poster pass works on: root id, main file and theme.
type Paper<'a> = (&'a str, &'a Utf8UnixPath, &'a Theme);

/// Renders the missing posters in the poster child and writes each one
/// that passes its checks into the cache. Returns how many it wrote, and
/// the widgets left without one.
fn render_missing(
    cx: &Core,
    paper: Paper,
    cwd: &Path,
    missing: &[&Wanted],
    cancel: &CancelToken,
    say: &mut dyn FnMut(String),
) -> (usize, Vec<NoPoster>) {
    let (root_id, main_rel, theme) = paper;
    let Some(exe) = cx.poster_exe() else {
        say(format!(
            "posters: {} not rendered: no poster renderer beside this program; placeholders stay",
            missing.len()
        ));
        let why = "no poster renderer beside this program";
        let failed = missing
            .iter()
            .map(|w| NoPoster::new(&w.widget.id, why))
            .collect();
        return (0, failed);
    };
    let mut owners = Vec::new();
    let mut all = Vec::new();
    let mut failed = Vec::new();
    for w in missing {
        match super::jobs(
            cx,
            root_id,
            main_rel,
            (w.widget, theme),
            &w.key,
            w.judged.as_deref(),
        ) {
            Ok(jobs) => {
                owners.push((*w, jobs.len()));
                all.extend(jobs);
            }
            Err(e) => {
                say(format!("poster {}: {e}", w.widget.id));
                failed.push(NoPoster::new(&w.widget.id, &e));
            }
        }
    }
    let pngs = render(cx, exe, cwd, &all, cancel);
    if cancel.is_cancelled() {
        return (0, Vec::new());
    }
    let mut pngs = pngs.into_iter();
    let (mut at, mut rendered) = (0, 0);
    for (w, n) in owners {
        let checked = check(&all[at..at + n], pngs.by_ref().take(n).collect());
        at += n;
        match checked {
            Ok(((pw, ph), png)) => match write_png(&w.png, &png) {
                Ok(()) => {
                    rendered += 1;
                    say(format!("poster {}: rendered {pw}x{ph}", w.widget.id));
                }
                Err(e) => {
                    say(format!("poster {}: {e}", w.widget.id));
                    failed.push(NoPoster::new(&w.widget.id, &e));
                }
            },
            Err(e) => {
                say(format!("poster {}: {e}", w.widget.id));
                failed.push(NoPoster::new(&w.widget.id, &e.message));
            }
        }
    }
    (rendered, failed)
}

/// Checks one widget's rendered PNGs against its jobs: its size, and the
/// poster's PNG (a pair's light one).
fn check(
    jobs: &[PosterJob],
    pngs: Vec<Result<Vec<u8>, PosterError>>,
) -> Result<((u32, u32), Vec<u8>), PosterError> {
    let mut pngs = pngs.into_iter().collect::<Result<Vec<_>, _>>()?;
    let size = match (jobs, pngs.as_slice()) {
        ([job], [png]) => job.finish(png)?,
        ([light, _], [l, d]) => super::finish_pair(light, l, d)?,
        _ => {
            return Err(PosterError::new(
                PosterCause::Crashed,
                String::from("the poster child answered the wrong number of jobs"),
            ));
        }
    };
    Ok((size, pngs.swap_remove(0)))
}

/// Writes `png` to `path`, replacing any earlier file there in one step.
fn write_png(path: &Path, png: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("png.part");
    std::fs::write(&tmp, png)
        .and_then(|_| std::fs::rename(&tmp, path))
        .map_err(|e| {
            // necro-allow rust/swallowed-error: best-effort cleanup; a leftover .part file is removed by the next cache sweep
            let _ = std::fs::remove_file(&tmp);
            format!("cannot write {}: {e}", path.display())
        })
}

/// Runs `jobs` in the poster child, `<exe> --render-posters --webview-dir
/// <cache>/poster-webview` in `cwd`: one JSON job per stdin line, one
/// [`PosterReply`] per stdout line, other stdout lines skipped. The child is
/// killed past the jobs' summed time limits plus [`PROCESS_SLACK_MS`], or on
/// `cancel`. One PNG or error per job, in order; fewer once cancelled.
fn render(
    cx: &Core,
    exe: &Path,
    cwd: &Path,
    jobs: &[PosterJob],
    cancel: &CancelToken,
) -> Vec<Result<Vec<u8>, PosterError>> {
    let all = |cause: PosterCause, e: &str| -> Vec<Result<Vec<u8>, PosterError>> {
        jobs.iter()
            .map(|_| Err(PosterError::new(cause, e.to_string())))
            .collect()
    };
    if jobs.is_empty() {
        return Vec::new();
    }
    let webview = cx.dirs().cache().join(WEBVIEW_DIR);
    if let Err(e) = std::fs::create_dir_all(&webview) {
        return all(
            PosterCause::Crashed,
            &format!("cannot create {}: {e}", webview.display()),
        );
    }
    let mut input = String::new();
    for j in jobs {
        match serde_json::to_string(j) {
            Ok(line) => input.push_str(&line),
            Err(e) => return all(PosterCause::Crashed, &format!("widget {}: {e}", j.widget)),
        }
        input.push('\n');
    }
    let mut spec = ChildSpec::new(exe, cwd);
    spec.args = vec![
        "--render-posters".into(),
        "--webview-dir".into(),
        webview.into(),
    ];
    spec.stdin = Some(input.into_bytes());
    spec.precheck = cx.engine().precheck.clone();
    let budget = jobs.iter().map(|j| j.timeout_ms).sum::<u64>() + PROCESS_SLACK_MS;
    let mut out = Vec::with_capacity(jobs.len());
    let ended = proc::run(
        &spec,
        std::time::Duration::from_millis(budget),
        cancel,
        &mut |stream, line| {
            if stream != Stream::Stdout {
                return ControlFlow::Continue(());
            }
            // Anything else on stdout (a toolkit's warning) is not a reply.
            let Ok(r) = serde_json::from_str::<PosterReply>(line) else {
                return ControlFlow::Continue(());
            };
            let job = &jobs[out.len()];
            out.push(if r.widget == job.widget {
                r.png()
            } else {
                Err(PosterError::new(
                    PosterCause::Crashed,
                    format!(
                        "the poster child answered for widget {} instead of {}",
                        r.widget, job.widget
                    ),
                ))
            });
            // Every job is answered: the child is done, whether or not it
            // gets to exit by itself.
            if out.len() == jobs.len() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        },
    );
    let unanswered = match ended {
        Ended::SpawnFailed(e) => return all(PosterCause::Crashed, &e),
        Ended::Updated(_) => return all(PosterCause::Updated, proc::UPDATED),
        // The pass reports nothing once cancelled.
        Ended::Cancelled => return out,
        Ended::TimedOut => PosterError::new(
            PosterCause::Timeout,
            format!("the poster child gave no answer within {budget} ms and was killed"),
        ),
        Ended::Exited(_) | Ended::Stopped => PosterError::new(
            PosterCause::Crashed,
            "the poster child stopped before answering".into(),
        ),
    };
    out.resize_with(jobs.len(), || Err(unanswered.clone()));
    out
}

#[cfg(test)]
mod tests;
