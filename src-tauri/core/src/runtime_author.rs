//! Custom widget runtime authoring: validate a package wherever it sits,
//! and install one that validates from any folder into a project.
//! Validation runs the package check and the static scan over a folder.
//! Neither approves anything: approval stays a user action in the app.

use crate::Core;
use crate::runtimes::{self, RuntimeManifest};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

/// A package judged on its files: the manifest when the package check
/// passed, every check and scan error, and the scan warnings.
#[derive(Debug)]
pub struct Validation {
    pub reference: String,
    pub path: String,
    pub manifest: Option<RuntimeManifest>,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl Validation {
    /// No errors: the package check passed and the scan is silent.
    pub fn valid(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Check the package files under `reference`: the manifest, the entry,
/// the vendored files and licences, a sample per required role, then the
/// static scan (errors refuse, warnings are carried).
pub fn validate_files(reference: &str, files: &BTreeMap<String, Vec<u8>>) -> Validation {
    let path = format!("{}/{reference}", runtimes::RUNTIMES_DIR);
    if !runtimes::valid_ref(reference) {
        return Validation {
            reference: reference.to_string(),
            path,
            manifest: None,
            errors: vec![format!(
                "runtime `{reference}` is not <name>@<major> (or names a reserved runtime)"
            )],
            warnings: Vec::new(),
        };
    }
    // A package extending a built-in is checked as the layered result.
    let layered = match runtimes::layered(reference, files) {
        Ok(l) => l,
        Err(e) => {
            return Validation {
                reference: reference.to_string(),
                path,
                manifest: None,
                errors: vec![e],
                warnings: Vec::new(),
            };
        }
    };
    let files = layered.as_ref().unwrap_or(files);
    match runtimes::check_package(reference, files) {
        Ok(m) => {
            let vendored: BTreeSet<String> = m.vendored_files();
            let report = runtimes::scan::scan(files, &vendored, m.capabilities.wasm);
            let line = |f: &runtimes::scan::Finding| {
                format!("{}:{}: [{}] {}", f.file, f.line, f.rule, f.message)
            };
            Validation {
                reference: reference.to_string(),
                path,
                manifest: Some(m),
                errors: report.errors.iter().map(line).collect(),
                warnings: report.warnings.iter().map(line).collect(),
            }
        }
        Err(e) => Validation {
            reference: reference.to_string(),
            path,
            manifest: None,
            errors: vec![e],
            warnings: Vec::new(),
        },
    }
}

const MAX_PACKAGE_FILES: usize = 4096;
const MAX_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;

/// Read a package folder into the files map the checks take: regular
/// files only, no symlinks, the walk capped like an installed package.
pub(crate) fn read_package(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut files = BTreeMap::new();
    let mut total: u64 = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let entries =
            std::fs::read_dir(&d).map_err(|e| format!("cannot read {}: {e}", d.display()))?;
        for e in entries {
            let p = e
                .map_err(|e| format!("cannot read {}: {e}", d.display()))?
                .path();
            let meta = std::fs::symlink_metadata(&p)
                .map_err(|e| format!("cannot stat {}: {e}", p.display()))?;
            if meta.is_symlink() {
                return Err(format!("{} is a link: packages carry copies", p.display()));
            }
            if meta.is_dir() {
                stack.push(p);
            } else if meta.is_file() {
                let rel = crate::fs::rel_to(dir, &p)?.into_string();
                // Read through the cap, not the stat: a file may grow between.
                let mut bytes = Vec::new();
                std::fs::File::open(&p)
                    .and_then(|f| {
                        f.take(MAX_PACKAGE_BYTES - total + 1)
                            .read_to_end(&mut bytes)
                    })
                    .map_err(|e| format!("cannot read {}: {e}", p.display()))?;
                total += bytes.len() as u64;
                if total > MAX_PACKAGE_BYTES {
                    return Err("the package is larger than 64 MiB".to_string());
                }
                files.insert(rel, bytes);
                if files.len() > MAX_PACKAGE_FILES {
                    return Err("the package holds more than 4096 files".to_string());
                }
            }
        }
    }
    Ok(files)
}

/// A package folder is named by its absolute path.
fn absolute(dir: &Path) -> Result<(), String> {
    if dir.is_absolute() {
        Ok(())
    } else {
        Err(format!(
            "a package folder is given by its absolute path, not {}",
            dir.display()
        ))
    }
}

/// Validate the package folder `dir` (absolute) as `reference` (never
/// approves).
pub fn validate_dir(reference: &str, dir: &Path) -> Result<Validation, String> {
    if !runtimes::valid_ref(reference) {
        return Ok(validate_files(reference, &BTreeMap::new()));
    }
    absolute(dir)?;
    if !dir.is_dir() {
        return Err(format!(
            "no package at {}: nothing to validate",
            dir.display()
        ));
    }
    let files = read_package(dir)?;
    let mut v = validate_files(reference, &files);
    v.path = dir.to_string_lossy().to_string();
    Ok(v)
}

/// Validate the project's installed copy of `reference` (never approves).
pub fn validate_project(cx: &Core, root_id: &str, reference: &str) -> Result<Validation, String> {
    let root = crate::fs::session_root(cx, root_id)?;
    if !runtimes::valid_ref(reference) {
        return Ok(validate_files(reference, &BTreeMap::new()));
    }
    let dir = root.join(runtimes::RUNTIMES_DIR).join(reference);
    if !dir.is_dir() {
        return Err(crate::widget_approval::not_installed(reference));
    }
    validate_dir(reference, &dir)
}

/// What an install did to the project's `runtimes/<ref>/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallOutcome {
    /// Copied into an empty place.
    Installed,
    /// A different copy was there, and `replace` swapped it out.
    Replaced,
    /// The project already held exactly these files: nothing written.
    Unchanged,
}

impl InstallOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Installed => "installed",
            Self::Replaced => "replaced",
            Self::Unchanged => "unchanged",
        }
    }
}

/// An install's result: the project-relative folder and its file count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub reference: String,
    pub rel: Utf8UnixPathBuf,
    pub files: usize,
    pub outcome: InstallOutcome,
}

/// Copy the package folder `from` (absolute) into the project as
/// `runtimes/<ref>/`. Only a package that validates (no errors) installs,
/// and a different copy already in the project is replaced only with
/// `replace`. Installing is copying reviewed files, not approving them:
/// the runtime runs only once the user approves its digest in the app.
pub fn install(
    cx: &Core,
    root_id: &str,
    from: &Path,
    reference: &str,
    replace: bool,
) -> Result<Installed, String> {
    crate::fs::session_root(cx, root_id)?;
    if !runtimes::valid_ref(reference) {
        return Err(format!(
            "`{reference}` is not a runtime reference (<name>@<major>)"
        ));
    }
    absolute(from)?;
    if !from.is_dir() {
        return Err(format!(
            "runtime {reference}: no package folder at {}",
            from.display()
        ));
    }
    let files = read_package(from)?;
    let v = validate_files(reference, &files);
    if !v.valid() {
        return Err(format!(
            "runtime {reference} does not validate, so it is not installed: {}",
            v.errors.join("; ")
        ));
    }
    let runtimes_dir = Utf8UnixPath::new(runtimes::RUNTIMES_DIR);
    let rel = runtimes_dir.join(reference);
    let root = crate::fs::session_root(cx, root_id)?;
    let existing = root.join(rel.as_str());
    let mut outcome = InstallOutcome::Installed;
    if let Ok(meta) = std::fs::symlink_metadata(&existing) {
        // A link is never the installed copy: replace swaps the link out.
        if !meta.is_symlink() && read_package(&existing).is_ok_and(|have| have == files) {
            return Ok(Installed {
                reference: reference.to_string(),
                rel,
                files: files.len(),
                outcome: InstallOutcome::Unchanged,
            });
        }
        if !replace {
            return Err(format!(
                "{rel}/ already holds a different copy of {reference}; pass replace to swap it for the one at from"
            ));
        }
        outcome = InstallOutcome::Replaced;
    }
    // Written beside the target, then swapped in, so the project never
    // holds a half-copied runtime.
    let staging = runtimes_dir.join(format!(".{reference}.installing"));
    let write = || -> Result<(), String> {
        crate::fs::make_dir(cx, root_id, runtimes_dir)?;
        if root.join(staging.as_str()).exists() {
            crate::fs::remove_path(cx, root_id, &staging, true)?;
        }
        crate::fs::make_dir(cx, root_id, &staging)?;
        let mut made: BTreeSet<Utf8UnixPathBuf> = BTreeSet::new();
        for (path, bytes) in &files {
            let path = Utf8UnixPath::new(path);
            // Each folder level in turn: a confined mkdir needs its parent.
            let mut dir = staging.clone();
            for part in path.parent().into_iter().flat_map(Utf8UnixPath::components) {
                dir.push(part);
                if made.insert(dir.clone()) {
                    crate::fs::make_dir(cx, root_id, &dir)?;
                }
            }
            crate::fs::write_bytes(cx, root_id, &staging.join(path), bytes)?;
        }
        if outcome == InstallOutcome::Replaced {
            if std::fs::symlink_metadata(&existing).is_ok_and(|m| m.is_symlink()) {
                remove_link(cx, &root, &existing)?;
            } else {
                crate::fs::remove_path(cx, root_id, &rel, true)?;
            }
        }
        crate::fs::rename_path(cx, root_id, &staging, &rel)
    };
    if let Err(e) = write() {
        // necro-allow rust/swallowed-error: best-effort cleanup; a failure leaves the hidden staging folder, which the next install of this runtime clears first
        let _ = crate::fs::remove_path(cx, root_id, &staging, true);
        return Err(format!("installing {reference} failed: {e}"));
    }
    Ok(Installed {
        reference: reference.to_string(),
        rel,
        files: files.len(),
        outcome,
    })
}

/// Remove the link at `link` itself, never what it points to; its folder
/// must resolve inside the project `root`.
fn remove_link(cx: &Core, root: &Path, link: &Path) -> Result<(), String> {
    let inside = link
        .parent()
        .and_then(|d| dunce::canonicalize(d).ok())
        .is_some_and(|d| d.starts_with(root));
    if !inside {
        return Err(format!(
            "forbidden path (outside project): {}",
            link.display()
        ));
    }
    // A Windows directory link is removed as a folder; neither call follows it.
    std::fs::remove_file(link)
        .or_else(|_| std::fs::remove_dir(link))
        .map_err(|e| format!("remove failed: {e}"))?;
    crate::watch::mark_removed(cx, link);
    Ok(())
}

/// What an agent does after an install, from the runtime's approval state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AfterInstall {
    /// It runs on the next compile.
    pub approved: bool,
    /// The project's auto-approval setting.
    pub auto_approve: bool,
    /// The user has to approve it: the agent asks them to.
    pub ask_user: bool,
    /// What to do or relay next.
    pub hint: String,
}

/// The agent's next step once `reference` is installed: nothing when the
/// user approved these exact files or auto-approval covers the change, else
/// ask the user. Auto-approval covers only an update to a runtime the user
/// already approved (same licence and vendored libraries), never a first
/// install or a revoked runtime, so the setting alone does not decide.
pub fn after_install(
    reference: &str,
    status: &crate::widget_approval::WidgetApprovalStatus,
) -> AfterInstall {
    use crate::widget_approval::{ApprovedVia, WidgetApprovalStatus};
    use maleficium_events::WidgetApprovalCause as Cause;
    let r = reference;
    match status {
        WidgetApprovalStatus::Approved(a) => AfterInstall {
            approved: true,
            auto_approve: a.auto_approve,
            ask_user: false,
            hint: match a.via {
                ApprovedVia::Auto => format!(
                    "The user approved {r} before and auto-approval is on, so this update runs on the next compile. Nothing to ask the user."
                ),
                ApprovedVia::User => format!(
                    "The user already approved exactly these files of {r}: it runs on the next compile. Nothing to ask the user."
                ),
            },
        },
        WidgetApprovalStatus::ApprovalRequired(q) => {
            let why = match q.cause {
                Cause::NeverApproved if q.auto_approve => format!(
                    "{r} is new to this project; auto-approval is on but only covers updates to a runtime the user already approved."
                ),
                Cause::NeverApproved => format!("{r} is new to this project."),
                Cause::Revoked => format!(
                    "The user revoked {r} in this project; tell them it is installed, and leave it to them."
                ),
                Cause::LicenseOrVendoredChanged => format!(
                    "{r} changed its licence or vendored libraries since the user approved it, which always needs the user, even with auto-approval on."
                ),
                Cause::DeclaredOriginsChanged => format!(
                    "{r} now declares origins the user's approval did not cover, which always needs the user, even with auto-approval on."
                ),
                Cause::ChangedSinceApproval => format!(
                    "{r} changed since the user approved it, and auto-approval is off for this project."
                ),
            };
            AfterInstall {
                approved: false,
                auto_approve: q.auto_approve,
                ask_user: true,
                hint: format!(
                    "Ask the user to approve {r}. {why} After the next compile, the status bar and the banner above the article link to {}, where they review and approve it. Do not retry, poll, or rework the runtime to get around this.",
                    q.panel
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let dir = crate::test_scratch::dir(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dunce::canonicalize(&dir).unwrap()
    }

    fn sample_dir(reference: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../embed-runtime/samples")
            .join(reference)
    }

    fn write_package(dir: &Path, files: &BTreeMap<String, Vec<u8>>) {
        for (rel, bytes) in files {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
    }

    /// A draft extending model@1: its identity and licence only.
    fn spin_view(dir: &Path) {
        let manifest = serde_json::json!({
            "contract": runtimes::COMPOSABLE_CONTRACT,
            "name": "spin-view",
            "version": "1.0.0",
            "title": "spin-view",
            "description": "model@1, with the parts the author replaces.",
            "authors": ["Author"],
            "license": "MIT-0",
            "extends": "model@1",
        });
        let licence = std::fs::read(sample_dir("caption-overlay@1").join("LICENSE")).unwrap();
        write_package(
            dir,
            &BTreeMap::from([
                (
                    "runtime.json".to_string(),
                    manifest.to_string().into_bytes(),
                ),
                ("LICENSE".to_string(), licence),
            ]),
        );
    }

    #[test]
    fn validate_reads_a_project_copy_and_flags_a_bad_ref() {
        let cx = &Core::default();
        let root = scratch("author-project");
        crate::grant_root(cx, "author", &root.to_string_lossy()).unwrap();
        let sample = read_package(&sample_dir("caption-overlay@1")).unwrap();
        write_package(&root.join("runtimes/caption-overlay@1"), &sample);
        let v = validate_project(cx, "author", "caption-overlay@1").unwrap();
        assert!(v.valid(), "{:?}", v.errors);
        assert!(v.path.ends_with("caption-overlay@1"));
        let missing = validate_project(cx, "author", "nope@1").unwrap_err();
        assert!(missing.contains("not installed"), "{missing}");
        let bad = validate_project(cx, "author", "Model@1").unwrap();
        assert!(!bad.valid() && bad.manifest.is_none());
    }

    #[test]
    fn install_copies_a_valid_folder_and_replaces_only_when_asked() {
        let cx = &Core::default();
        let from = scratch("install-draft");
        let root = scratch("install-project");
        crate::grant_root(cx, "inst", &root.to_string_lossy()).unwrap();
        spin_view(&from);

        let first = install(cx, "inst", &from, "spin-view@1", false).unwrap();
        assert_eq!(first.outcome, InstallOutcome::Installed);
        assert_eq!(first.rel, "runtimes/spin-view@1");
        let installed = read_package(&root.join("runtimes/spin-view@1")).unwrap();
        assert_eq!(installed, read_package(&from).unwrap());
        assert_eq!(first.files, installed.len());
        assert!(validate_project(cx, "inst", "spin-view@1").unwrap().valid());
        assert!(!root.join("runtimes/.spin-view@1.installing").exists());

        let again = install(cx, "inst", &from, "spin-view@1", false).unwrap();
        assert_eq!(again.outcome, InstallOutcome::Unchanged);

        // The author replaces model@1's viewer: a different copy is in the
        // project.
        let model = crate::builtins::by_ref("model@1").unwrap();
        let mut text = String::from_utf8(model.files["viewer.js"].clone()).unwrap();
        text.push_str("\n// edited\n");
        std::fs::write(from.join("viewer.js"), &text).unwrap();
        let refused = install(cx, "inst", &from, "spin-view@1", false).unwrap_err();
        assert!(refused.contains("pass replace"), "{refused}");
        let swapped = install(cx, "inst", &from, "spin-view@1", true).unwrap();
        assert_eq!(swapped.outcome, InstallOutcome::Replaced);
        assert_eq!(
            std::fs::read_to_string(root.join("runtimes/spin-view@1/viewer.js")).unwrap(),
            text
        );
    }

    #[cfg(unix)]
    #[test]
    fn install_replaces_a_linked_copy_without_touching_its_target() {
        let cx = &Core::default();
        let from = scratch("install-link-draft");
        let root = scratch("install-link-project");
        crate::grant_root(cx, "link", &root.to_string_lossy()).unwrap();
        spin_view(&from);
        // runtimes/spin-view@1 links to another folder of the project
        // holding the same files.
        let target = root.join("keep");
        write_package(&target, &read_package(&from).unwrap());
        std::fs::create_dir_all(root.join("runtimes")).unwrap();
        std::os::unix::fs::symlink(&target, root.join("runtimes/spin-view@1")).unwrap();

        let refused = install(cx, "link", &from, "spin-view@1", false).unwrap_err();
        assert!(refused.contains("pass replace"), "{refused}");
        let swapped = install(cx, "link", &from, "spin-view@1", true).unwrap();
        assert_eq!(swapped.outcome, InstallOutcome::Replaced);
        let installed = root.join("runtimes/spin-view@1");
        assert!(!std::fs::symlink_metadata(&installed).unwrap().is_symlink());
        assert_eq!(
            read_package(&installed).unwrap(),
            read_package(&from).unwrap()
        );
        assert_eq!(
            read_package(&target).unwrap(),
            read_package(&from).unwrap(),
            "the link's target is untouched"
        );
    }

    #[test]
    fn install_refuses_an_invalid_folder_a_missing_one_and_a_bad_ref() {
        let cx = &Core::default();
        let root = scratch("install-refuse-project");
        crate::grant_root(cx, "refuse", &root.to_string_lossy()).unwrap();
        let bad = sample_dir("bad-cdn@1");
        let e = install(cx, "refuse", &bad, "bad-cdn@1", false).unwrap_err();
        assert!(
            e.contains("does not validate") && e.contains("url-load"),
            "{e}"
        );
        assert!(!root.join("runtimes/bad-cdn@1").exists());
        let e = install(cx, "refuse", &root.join("gone"), "nope@1", false).unwrap_err();
        assert!(e.contains("no package folder"), "{e}");
        let e = install(cx, "refuse", Path::new("rel/x@1"), "x-view@1", false).unwrap_err();
        assert!(e.contains("absolute path"), "{e}");
        let e = install(cx, "refuse", &bad, "../x@1", false).unwrap_err();
        assert!(e.contains("not a runtime reference"), "{e}");
        assert!(install(cx, "ungranted", &bad, "bad-cdn@1", false).is_err());
    }

    #[test]
    fn validate_reports_scan_errors_and_never_approves() {
        let v = validate_dir("bad-cdn@1", &sample_dir("bad-cdn@1")).unwrap();
        assert!(!v.valid());
        assert!(
            v.manifest.is_some(),
            "the package check passes; the scan refuses"
        );
        assert!(
            v.errors.iter().any(|e| e.contains("url-load")),
            "{:?}",
            v.errors
        );
        let v = validate_dir("caption-overlay@1", &sample_dir("caption-overlay@1")).unwrap();
        assert!(v.valid(), "{:?}", v.errors);
        let missing = validate_dir("gone@1", &sample_dir("gone@1")).unwrap_err();
        assert!(missing.contains("nothing to validate"), "{missing}");
        let src = include_str!("runtime_author.rs");
        let head = src.split("#[cfg(test)]").next().unwrap_or(src);
        for f in ["approve(", "revoke(", "decide_runtime(", "review_runtime("] {
            assert!(
                !head.contains(f),
                "validate and install must never call {f}"
            );
        }
    }
}
