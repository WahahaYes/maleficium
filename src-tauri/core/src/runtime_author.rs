//! Authoring drafts for custom widget runtimes: scaffold a new package
//! into the user library and validate a package wherever it sits.
//!
//! The scaffold writes a caption-overlay-shaped draft (its files are the
//! documented sample, embedded): `runtime.json`, a classic `index.html`
//! that loads the built `bridge.js`, `samples/` for the required role,
//! and `LICENSE`, with the kit modules it is asked for pinned in its
//! manifest. `--extends <builtin>` writes a draft layered on a
//! built-in instead ([`crate::runtimes::layer`]): only its `runtime.json`
//! and `LICENSE`, so every part, sample and field is the built-in's until
//! the author replaces one, and it validates untouched. Validation runs the
//! package check and the static scan over a folder. Neither approves
//! anything: approval stays a user action in the app.

use crate::Core;
use crate::runtimes::{self, RuntimeManifest};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The user library of runtime drafts, under the app-data dir.
pub const LIBRARY_DIR: &str = "maleficium-runtimes";
/// New drafts start at major 1.
const DRAFT_VERSION: &str = "1.0.0";

const DRAFT_MANIFEST: &str =
    include_str!("../../../embed-runtime/samples/caption-overlay@1/runtime.json");
const DRAFT_ENTRY: &str =
    include_str!("../../../embed-runtime/samples/caption-overlay@1/index.html");
const DRAFT_SAMPLE: &[u8] =
    include_bytes!("../../../embed-runtime/samples/caption-overlay@1/samples/photo.svg");
const DRAFT_LICENSE: &str =
    include_str!("../../../embed-runtime/samples/caption-overlay@1/LICENSE");
const BRIDGE_JS: &[u8] = include_bytes!("../../../embed-runtime/built/bridge/bridge.js");

/// The user library dir: every draft sits at `<it>/<name>@1/`.
pub fn library_dir() -> PathBuf {
    crate::data_base_dir().join(LIBRARY_DIR)
}

/// One draft: its `<name>@1` reference and its files by package path.
pub struct Draft {
    pub reference: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

/// The draft's files for `name`, from the documented sample (on the kit
/// modules `kit` lists, when any) or layered on the built-in `extends`
/// names, which brings its own kit. Only the name (and the title) and the
/// kit are parameterized.
pub fn draft_files(name: &str, extends: Option<&str>, kit: &[String]) -> Result<Draft, String> {
    if !runtimes::valid_name(name) {
        return Err(format!(
            "`{name}` is not a runtime name: a lowercase letter, 1 to 39 letters, digits or dashes, not a built-in"
        ));
    }
    let reference = format!("{name}@1");
    let files = match extends {
        None => plain_files(name, kit)?,
        Some(base) if !kit.is_empty() => {
            return Err(format!(
                "a draft extending {base} runs on {base}'s kit; give kit only to a plain draft"
            ));
        }
        Some(base) => {
            let files = extending_files(name, base)?;
            // An unknown or unextendable base is refused here, not at validate.
            runtimes::layered(&reference, &files)?;
            files
        }
    };
    Ok(Draft { reference, files })
}

fn manifest_text(name: &str, kit: &[String]) -> Result<String, String> {
    let mut v: serde_json::Value = serde_json::from_str(DRAFT_MANIFEST)
        .map_err(|e| format!("the sample manifest broke: {e}"))?;
    v["name"] = serde_json::Value::String(name.to_string());
    v["title"] = serde_json::Value::String(name.to_string());
    if !kit.is_empty() {
        v["contract"] = runtimes::COMPOSABLE_CONTRACT.into();
        v["kit"] = serde_json::json!({
            "version": format!("{}@{}", runtimes::KIT_NAME, runtimes::KIT_MAJOR),
            "modules": kit,
        });
    }
    let mut text =
        serde_json::to_string_pretty(&v).map_err(|e| format!("the sample manifest broke: {e}"))?;
    text.push('\n');
    Ok(text)
}

/// The caption-overlay-shaped draft: the sample's manifest (named, with
/// the kit pinned), entry (loading the built bridge), sample and licence.
fn plain_files(name: &str, kit: &[String]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut listed: Vec<String> = Vec::new();
    for m in kit {
        if !listed.contains(m) {
            listed.push(m.clone());
        }
    }
    // An unknown module is refused here, not at validate.
    crate::kit::KitSet::embedded().resolve(&listed)?;
    let (head, tail) = DRAFT_ENTRY
        .split_once("  </body>")
        .ok_or_else(|| "the sample entry has no </body> (update the scaffold)".to_string())?;
    let mut entry = String::with_capacity(DRAFT_ENTRY.len() + 64);
    entry.push_str(head);
    if !listed.is_empty() {
        let globals: Vec<String> = listed.iter().map(|m| format!("mkit.{m}")).collect();
        entry.push_str(&format!(
            "    <!-- The kit is spliced in ahead of the first script: {} -->\n",
            globals.join(", ")
        ));
    }
    entry.push_str("    <script src=\"bridge.js\"></script>\n");
    entry.push_str("  </body>");
    entry.push_str(tail);
    Ok(BTreeMap::from([
        (
            "runtime.json".to_string(),
            manifest_text(name, &listed)?.into_bytes(),
        ),
        ("index.html".to_string(), entry.into_bytes()),
        ("bridge.js".to_string(), BRIDGE_JS.to_vec()),
        ("samples/photo.svg".to_string(), DRAFT_SAMPLE.to_vec()),
        ("LICENSE".to_string(), DRAFT_LICENSE.as_bytes().to_vec()),
    ]))
}

/// A draft extending the built-in `base`: its own identity and `extends`,
/// and its licence. Everything else is the built-in's, by inheritance.
fn extending_files(name: &str, base: &str) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let v = serde_json::json!({
        "contract": runtimes::COMPOSABLE_CONTRACT,
        "name": name,
        "version": DRAFT_VERSION,
        "title": name,
        "description": format!("{base}, with the parts the author replaces."),
        "authors": ["Author"],
        "license": "MIT-0",
        "extends": base,
    });
    let mut text =
        serde_json::to_string_pretty(&v).map_err(|e| format!("the draft manifest broke: {e}"))?;
    text.push('\n');
    Ok(BTreeMap::from([
        ("runtime.json".to_string(), text.into_bytes()),
        ("LICENSE".to_string(), DRAFT_LICENSE.as_bytes().to_vec()),
    ]))
}

/// Write the draft for `name` into `base/<name>@1/`, refused when that
/// folder exists and is not empty. Returns the draft dir.
pub fn scaffold_into(
    base: &Path,
    name: &str,
    extends: Option<&str>,
    kit: &[String],
) -> Result<PathBuf, String> {
    let draft = draft_files(name, extends, kit)?;
    let dest = base.join(&draft.reference);
    if dest.exists() {
        let empty = dest.is_dir()
            && dest
                .read_dir()
                .map(|mut d| d.next().is_none())
                .unwrap_or(false);
        if !empty {
            return Err(format!(
                "{} already exists and is not empty",
                dest.display()
            ));
        }
    }
    for (rel, bytes) in &draft.files {
        let p = dest.join(rel);
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        std::fs::write(&p, bytes).map_err(|e| format!("cannot write {rel}: {e}"))?;
    }
    Ok(dest)
}

/// Write the draft for `name` into the user library. See [`scaffold_into`].
pub fn scaffold(name: &str, extends: Option<&str>, kit: &[String]) -> Result<PathBuf, String> {
    scaffold_into(&library_dir(), name, extends, kit)
}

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
                let rel = p
                    .strip_prefix(dir)
                    .map_err(|_| format!("{} left its folder", p.display()))?
                    .to_string_lossy()
                    .replace('\\', "/");
                total += meta.len();
                if total > MAX_PACKAGE_BYTES {
                    return Err("the package is larger than 64 MiB".to_string());
                }
                files.insert(
                    rel,
                    std::fs::read(&p).map_err(|e| format!("cannot read {}: {e}", p.display()))?,
                );
                if files.len() > MAX_PACKAGE_FILES {
                    return Err("the package holds more than 4096 files".to_string());
                }
            }
        }
    }
    Ok(files)
}

/// Validate the package folder `dir` as `reference` (never approves).
pub fn validate_dir(reference: &str, dir: &Path) -> Result<Validation, String> {
    if !runtimes::valid_ref(reference) {
        return Ok(validate_files(reference, &BTreeMap::new()));
    }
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

/// Validate the user library's copy of `reference` (never approves).
pub fn validate_library(reference: &str) -> Result<Validation, String> {
    let dir = library_dir().join(reference);
    if !dir.is_dir() {
        return Err(format!(
            "runtime {reference}: not installed in the library (no {LIBRARY_DIR}/{reference}/)"
        ));
    }
    validate_dir(reference, &dir)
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
    pub rel: String,
    pub files: usize,
    pub outcome: InstallOutcome,
}

/// Copy the user library's draft of `reference` into the project as
/// `runtimes/<ref>/`. Only a draft that validates (no errors) installs,
/// and a different copy already in the project is replaced only with
/// `replace`. Installing is copying reviewed files, not approving them:
/// the runtime runs only once the user approves its digest in the app.
pub fn install(
    cx: &Core,
    root_id: &str,
    reference: &str,
    replace: bool,
) -> Result<Installed, String> {
    install_from(cx, root_id, &library_dir(), reference, replace)
}

pub(crate) fn install_from(
    cx: &Core,
    root_id: &str,
    library: &Path,
    reference: &str,
    replace: bool,
) -> Result<Installed, String> {
    crate::fs::session_root(cx, root_id)?;
    if !runtimes::valid_ref(reference) {
        return Err(format!(
            "`{reference}` is not a runtime reference (<name>@<major>)"
        ));
    }
    let draft = library.join(reference);
    if !draft.is_dir() {
        return Err(format!(
            "runtime {reference}: not in the library (no {LIBRARY_DIR}/{reference}/); scaffold it first"
        ));
    }
    let files = read_package(&draft)?;
    let v = validate_files(reference, &files);
    if !v.valid() {
        return Err(format!(
            "runtime {reference} does not validate, so it is not installed: {}",
            v.errors.join("; ")
        ));
    }
    let rel = format!("{}/{reference}", runtimes::RUNTIMES_DIR);
    let root = crate::fs::session_root(cx, root_id)?;
    let existing = root.join(&rel);
    let mut outcome = InstallOutcome::Installed;
    if existing.exists() {
        if read_package(&existing).is_ok_and(|have| have == files) {
            return Ok(Installed {
                reference: reference.to_string(),
                rel,
                files: files.len(),
                outcome: InstallOutcome::Unchanged,
            });
        }
        if !replace {
            return Err(format!(
                "{rel}/ already holds a different copy of {reference}; pass replace to swap it for the library's"
            ));
        }
        outcome = InstallOutcome::Replaced;
    }
    // Written beside the target, then swapped in, so the project never
    // holds a half-copied runtime.
    let staging = format!("{}/.{reference}.installing", runtimes::RUNTIMES_DIR);
    let write = || -> Result<(), String> {
        crate::fs::make_dir(cx, root_id, runtimes::RUNTIMES_DIR)?;
        if root.join(&staging).exists() {
            crate::fs::remove_path(cx, root_id, &staging, true)?;
        }
        crate::fs::make_dir(cx, root_id, &staging)?;
        let mut made: BTreeSet<String> = BTreeSet::new();
        for (path, bytes) in &files {
            // Each folder level in turn: a confined mkdir needs its parent.
            let mut dir = staging.clone();
            for part in path
                .split('/')
                .rev()
                .skip(1)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                dir = format!("{dir}/{part}");
                if made.insert(dir.clone()) {
                    crate::fs::make_dir(cx, root_id, &dir)?;
                }
            }
            crate::fs::write_bytes(cx, root_id, &format!("{staging}/{path}"), bytes)?;
        }
        if outcome == InstallOutcome::Replaced {
            crate::fs::remove_path(cx, root_id, &rel, true)?;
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
                Cause::ChangedSinceApproval | Cause::DeclaredOriginsChanged => format!(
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

    fn scratch(name: &str) -> PathBuf {
        let dir = crate::test_scratch::dir(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_dir(reference: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../embed-runtime/samples")
            .join(reference)
    }

    #[test]
    fn a_fresh_draft_passes_the_package_check_with_a_silent_scan() {
        let base = scratch("author-plain");
        let dir = scaffold_into(&base, "orbit-view", None, &[]).unwrap();
        assert_eq!(dir, base.join("orbit-view@1"));
        let files = read_package(&dir).unwrap();
        assert_eq!(
            files.keys().cloned().collect::<Vec<_>>(),
            [
                "LICENSE",
                "bridge.js",
                "index.html",
                "runtime.json",
                "samples/photo.svg"
            ]
        );
        let m = runtimes::check_package("orbit-view@1", &files).unwrap();
        assert_eq!(m.name, "orbit-view");
        assert_eq!(m.title, "orbit-view");
        let report = runtimes::scan::scan(&files, &m.vendored_files(), m.capabilities.wasm);
        let shown = |fs: &[runtimes::scan::Finding]| {
            fs.iter()
                .map(|f| format!("{}:{}: {}", f.file, f.line, f.message))
                .collect::<Vec<_>>()
        };
        assert!(report.errors.is_empty(), "{:?}", shown(&report.errors));
        assert!(report.warnings.is_empty(), "{:?}", shown(&report.warnings));
        let v = validate_dir("orbit-view@1", &dir).unwrap();
        assert!(v.valid());
        assert!(v.manifest.is_some() && v.errors.is_empty() && v.warnings.is_empty());

        // On the kit: the listed modules pinned once, and still clean.
        let kit = ["axes", "controls", "axes"].map(String::from);
        let dir = scaffold_into(&base, "kit-view", None, &kit).unwrap();
        let v = validate_dir("kit-view@1", &dir).unwrap();
        assert!(v.valid(), "{:?}", v.errors);
        assert!(v.warnings.is_empty(), "{:?}", v.warnings);
        let pinned = v.manifest.unwrap().kit.unwrap();
        assert_eq!(pinned.version, "m-kit@1");
        assert_eq!(pinned.modules, ["axes", "controls"]);
        let entry = std::fs::read_to_string(dir.join("index.html")).unwrap();
        assert!(entry.contains("mkit.axes, mkit.controls"), "{entry}");
        let unknown = scaffold_into(&base, "odd-view", None, &["sliders".into()]).unwrap_err();
        assert!(unknown.contains("sliders"), "{unknown}");
        let layered = scaffold_into(&base, "odd-view", Some("chart@1"), &kit).unwrap_err();
        assert!(layered.contains("chart@1's kit"), "{layered}");
        assert!(!base.join("odd-view@1").exists());
    }

    #[test]
    fn scaffold_names_follow_the_name_rules() {
        let base = scratch("author-names");
        for bad in [
            "Model",
            "m-x",
            "maleficium-x",
            "x",
            "x@1",
            "has space",
            "UPPER",
        ] {
            assert!(scaffold_into(&base, bad, None, &[]).is_err(), "{bad}");
        }
        for bad in ["nope@0", "table@1"] {
            assert!(
                scaffold_into(&base, "fine-name", Some(bad), &[]).is_err(),
                "{bad}"
            );
        }
        assert!(scaffold_into(&base, "fine-name", Some("model@1"), &[]).is_ok());
    }

    #[test]
    fn scaffold_refuses_a_non_empty_folder() {
        let base = scratch("author-exists");
        scaffold_into(&base, "taken", None, &[]).unwrap();
        let again = scaffold_into(&base, "taken", None, &[]).unwrap_err();
        assert!(again.contains("not empty"), "{again}");
    }

    #[test]
    fn a_draft_extending_model_inherits_its_viewer_and_validates_untouched() {
        let base = scratch("author-model");
        let dir = scaffold_into(&base, "spin-view", Some("model@1"), &[]).unwrap();
        let files = read_package(&dir).unwrap();
        assert_eq!(
            files.keys().map(String::as_str).collect::<Vec<_>>(),
            ["LICENSE", "runtime.json"],
            "only its identity and licence: the rest is model@1's"
        );
        // Untouched, the draft is approvable: it checks and scans clean as
        // the layered result.
        let v = validate_dir("spin-view@1", &dir).unwrap();
        assert!(v.valid(), "{:?}", v);
        let m = v.manifest.unwrap();
        assert_eq!(
            (m.name.as_str(), m.extends.as_deref()),
            ("spin-view", Some("model@1"))
        );
        assert!(m.capabilities.webgl);
        assert!(m.primary_role() == "model" && m.sources["model"].required);
        assert_eq!(m.kit.unwrap().modules, ["scene3d"]);
        let layered = runtimes::layered("spin-view@1", &files).unwrap().unwrap();
        let model = crate::builtins::by_ref("model@1").unwrap();
        for p in ["index.html", "viewer.js", "samples/model.glb"] {
            assert_eq!(layered[p], model.files[p], "{p} is model@1's");
        }
        // A base that cannot be extended, or is no built-in, is refused at
        // the scaffold, with nothing written.
        for (from, why) in [
            ("table@1", "table@1 cannot be a base"),
            ("nope@1", "`nope@1` is not a built-in runtime"),
        ] {
            let e = scaffold_into(&base, "other-view", Some(from), &[]).unwrap_err();
            assert!(e.contains(why), "{from}: {e}");
            assert!(!base.join("other-view@1").exists());
        }
    }

    #[test]
    fn validate_reads_a_project_copy_and_flags_a_bad_ref() {
        let cx = &Core::default();
        let dir = scratch("author-project");
        let root = dunce::canonicalize(&dir).unwrap();
        crate::grant_root(cx, "author", &root.to_string_lossy()).unwrap();
        scaffold_into(&dir.join("runtimes"), "orbit-view", None, &[]).unwrap();
        let v = validate_project(cx, "author", "orbit-view@1").unwrap();
        assert!(v.valid(), "{:?}", v.errors);
        assert!(v.path.ends_with("orbit-view@1"));
        let missing = validate_project(cx, "author", "nope@1").unwrap_err();
        assert!(missing.contains("not installed"), "{missing}");
        let bad = validate_project(cx, "author", "Model@1").unwrap();
        assert!(!bad.valid() && bad.manifest.is_none());
    }

    #[test]
    fn install_copies_a_valid_draft_and_replaces_only_when_asked() {
        let cx = &Core::default();
        let library = scratch("install-library");
        let dir = scratch("install-project");
        let root = dunce::canonicalize(&dir).unwrap();
        crate::grant_root(cx, "inst", &root.to_string_lossy()).unwrap();
        scaffold_into(&library, "spin-view", Some("model@1"), &[]).unwrap();

        let first = install_from(cx, "inst", &library, "spin-view@1", false).unwrap();
        assert_eq!(first.outcome, InstallOutcome::Installed);
        assert_eq!(first.rel, "runtimes/spin-view@1");
        let installed = read_package(&root.join("runtimes/spin-view@1")).unwrap();
        assert_eq!(
            installed,
            read_package(&library.join("spin-view@1")).unwrap()
        );
        assert_eq!(first.files, installed.len());
        assert!(validate_project(cx, "inst", "spin-view@1").unwrap().valid());
        assert!(!root.join("runtimes/.spin-view@1.installing").exists());

        let again = install_from(cx, "inst", &library, "spin-view@1", false).unwrap();
        assert_eq!(again.outcome, InstallOutcome::Unchanged);

        // The author replaces model@1's viewer: a different copy is in the
        // project.
        let viewer = library.join("spin-view@1/viewer.js");
        let model = crate::builtins::by_ref("model@1").unwrap();
        let mut text = String::from_utf8(model.files["viewer.js"].clone()).unwrap();
        text.push_str("\n// edited\n");
        std::fs::write(&viewer, &text).unwrap();
        let refused = install_from(cx, "inst", &library, "spin-view@1", false).unwrap_err();
        assert!(refused.contains("pass replace"), "{refused}");
        let swapped = install_from(cx, "inst", &library, "spin-view@1", true).unwrap();
        assert_eq!(swapped.outcome, InstallOutcome::Replaced);
        assert_eq!(
            std::fs::read_to_string(root.join("runtimes/spin-view@1/viewer.js")).unwrap(),
            text
        );
    }

    #[test]
    fn install_refuses_an_invalid_draft_a_missing_one_and_a_bad_ref() {
        let cx = &Core::default();
        let library = scratch("install-refuse-library");
        let dir = scratch("install-refuse-project");
        let root = dunce::canonicalize(&dir).unwrap();
        crate::grant_root(cx, "refuse", &root.to_string_lossy()).unwrap();
        let bad = library.join("bad-cdn@1");
        std::fs::create_dir_all(&bad).unwrap();
        for (rel, bytes) in read_package(&sample_dir("bad-cdn@1")).unwrap() {
            let p = bad.join(&rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
        let e = install_from(cx, "refuse", &library, "bad-cdn@1", false).unwrap_err();
        assert!(
            e.contains("does not validate") && e.contains("url-load"),
            "{e}"
        );
        assert!(!root.join("runtimes/bad-cdn@1").exists());
        let e = install_from(cx, "refuse", &library, "nope@1", false).unwrap_err();
        assert!(e.contains("not in the library"), "{e}");
        let e = install_from(cx, "refuse", &library, "../x@1", false).unwrap_err();
        assert!(e.contains("not a runtime reference"), "{e}");
        assert!(install_from(cx, "ungranted", &library, "nope@1", false).is_err());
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
            assert!(!head.contains(f), "validate must never call {f}");
        }
    }
}
