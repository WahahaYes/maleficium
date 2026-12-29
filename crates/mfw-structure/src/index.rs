//! The project index: every file under a project root, the text of each
//! text file (from disk, or from an unsaved editor buffer laid over it), the
//! symbols of each TeX file, and the project-wide maps built from them
//! (label, bib entry and macro definitions).
//!
//! The one index every project feature reads: search, replace, the file
//! finder, go-to-definition, and the structure tools. Pure by contract:
//! callers feed it paths and text, it never touches the fs. Paths are
//! root-relative with `/` separators.

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use serde::Serialize;
use ts_rs::TS;
use typed_path::Utf8UnixPathBuf;

use crate::{KeyAt, MacroAt, Symbols, definition, graph, replace, search};

/// Where a file's indexed text came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    Disk,
    /// An unsaved editor buffer laid over the file.
    Buffer,
}

/// What the caller found on disk for one path.
#[derive(Debug, Clone, PartialEq)]
pub enum Disk {
    Text(String),
    /// A file with no text to index, of this size.
    Listed(u64),
}

/// A place in the project: root-relative file and 1-based line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Loc {
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
    pub line: u32,
}

/// One macro definition and where it is.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct MacroDef {
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
    pub line: u32,
    pub command: String,
    pub params: Option<u8>,
    pub body: String,
}

/// One macro the project defines, by name: what a math preview needs to
/// render the source the way the document reads it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct ProjectMacro {
    /// With its backslash, as written.
    pub name: String,
    /// The defining command (`newcommand`, `DeclareMathOperator`, `def`, ...).
    pub command: String,
    pub params: Option<u8>,
    pub body: String,
}

/// Project-wide definition maps, keyed as written: label keys, bib entry
/// keys, macro names with their backslash. Each key lists every definition
/// in path order, so a duplicate shows as a second entry.
#[derive(Debug, Default)]
pub struct Maps {
    pub labels: HashMap<String, Vec<Loc>>,
    pub bib_entries: HashMap<String, Vec<Loc>>,
    pub macros: HashMap<String, Vec<MacroDef>>,
}

/// Extensions whose text is parsed for symbols.
const TEX_EXTENSIONS: &[&str] = &[
    ".tex", ".sty", ".cls", ".ltx", ".dtx", ".def", ".clo", ".bbx", ".cbx", ".lbx", ".tikz", ".pgf",
];

/// True for a file parsed for TeX symbols.
fn is_tex_path(rel: &str) -> bool {
    TEX_EXTENSIONS.contains(&crate::files::ext_of(rel).as_str())
}

/// True for a bibliography database.
fn is_bib_path(rel: &str) -> bool {
    crate::files::ext_of(rel) == ".bib"
}

#[derive(Debug)]
struct Derived {
    revision: String,
    symbols: Option<Symbols>,
    bib: Vec<KeyAt>,
}

#[derive(Debug)]
struct Record {
    disk: Option<Disk>,
    overlay: Option<String>,
    derived: Derived,
}

impl Record {
    fn text(&self) -> Option<(&str, Source)> {
        match (&self.overlay, &self.disk) {
            (Some(t), _) => Some((t, Source::Buffer)),
            (None, Some(Disk::Text(t))) => Some((t, Source::Disk)),
            _ => None,
        }
    }
}

fn derive(rel: &str, text: Option<&str>) -> Derived {
    let revision = crate::revision([(rel, text.unwrap_or(""))]);
    let symbols = text.filter(|_| is_tex_path(rel)).map(crate::symbols);
    let bib = text
        .filter(|_| is_bib_path(rel))
        .map(crate::symbols::bib_keys)
        .unwrap_or_default();
    Derived {
        revision,
        symbols,
        bib,
    }
}

/// One indexed file as readers see it: the buffer text when one is laid
/// over the file, else the disk text.
#[derive(Debug, Clone, Copy)]
pub struct FileView<'a> {
    pub rel: &'a str,
    /// `None` for a listed file with no text.
    pub text: Option<&'a str>,
    pub source: Source,
    /// Content revision of `text` (FNV over path and text).
    pub revision: &'a str,
    pub symbols: Option<&'a Symbols>,
    /// Bib entry keys of a `.bib` file.
    pub bib: &'a [KeyAt],
    /// Size of the text, or of the file on disk when it has none.
    pub bytes: u64,
}

/// Files, texts and symbols of one project.
#[derive(Debug, Default)]
pub struct ProjectIndex {
    files: BTreeMap<String, Record>,
    maps: OnceLock<Maps>,
}

impl ProjectIndex {
    pub fn new() -> Self {
        Self::default()
    }

    fn changed(&mut self, rel: &str) {
        self.maps = OnceLock::new();
        if let Some(r) = self.files.get_mut(rel) {
            let text = r.text().map(|(t, _)| t);
            r.derived = derive(rel, text);
        }
    }

    /// Record what disk holds for `rel`. An overlay on it stays.
    pub fn set_disk(&mut self, rel: &str, disk: Disk) {
        match self.files.get_mut(rel) {
            Some(r) => r.disk = Some(disk),
            None => {
                self.files.insert(
                    rel.to_string(),
                    Record {
                        disk: Some(disk),
                        overlay: None,
                        derived: derive(rel, None),
                    },
                );
            }
        }
        self.changed(rel);
    }

    /// Forget `rel` on disk. A file with an overlay stays, as buffer text
    /// the user has not saved anywhere yet.
    pub fn remove(&mut self, rel: &str) {
        let keep = match self.files.get_mut(rel) {
            Some(r) => {
                r.disk = None;
                r.overlay.is_some()
            }
            None => return,
        };
        if keep {
            self.changed(rel);
        } else {
            self.files.remove(rel);
            self.maps = OnceLock::new();
        }
    }

    /// Lay unsaved buffer text over `rel`, or lift it (`None`).
    pub fn set_overlay(&mut self, rel: &str, text: Option<String>) {
        match (self.files.get_mut(rel), text) {
            (Some(r), t) => {
                if r.overlay == t {
                    return;
                }
                r.overlay = t;
                if r.disk.is_none() && r.overlay.is_none() {
                    self.files.remove(rel);
                    self.maps = OnceLock::new();
                    return;
                }
            }
            (None, Some(t)) => {
                self.files.insert(
                    rel.to_string(),
                    Record {
                        disk: None,
                        overlay: Some(t),
                        derived: derive(rel, None),
                    },
                );
            }
            (None, None) => return,
        }
        self.changed(rel);
    }

    fn view<'a>(&'a self, rel: &'a str, r: &'a Record) -> FileView<'a> {
        let text = r.text();
        let disk_bytes = match r.disk {
            Some(Disk::Listed(bytes)) => bytes,
            _ => 0,
        };
        FileView {
            rel,
            text: text.map(|(t, _)| t),
            source: text.map(|(_, s)| s).unwrap_or(Source::Disk),
            revision: &r.derived.revision,
            symbols: r.derived.symbols.as_ref(),
            bib: &r.derived.bib,
            bytes: text.map(|(t, _)| t.len() as u64).unwrap_or(disk_bytes),
        }
    }

    pub fn get(&self, rel: &str) -> Option<FileView<'_>> {
        self.files.get_key_value(rel).map(|(k, r)| self.view(k, r))
    }

    /// Every file, in path order.
    pub fn iter(&self) -> impl Iterator<Item = FileView<'_>> {
        self.files.iter().map(|(k, r)| self.view(k, r))
    }

    /// Every macro the project defines, by name: the first definition in
    /// path order. A body cut at `MACRO_BODY_MAX` is left out, since
    /// it no longer says what the macro does.
    pub fn macro_list(&self) -> Vec<ProjectMacro> {
        let mut out: Vec<ProjectMacro> = self
            .maps()
            .macros
            .iter()
            .filter_map(|(name, defs)| {
                let d = defs.first()?;
                (d.body.len() <= crate::symbols::MACRO_BODY_MAX).then(|| ProjectMacro {
                    name: name.clone(),
                    command: d.command.clone(),
                    params: d.params,
                    body: d.body.clone(),
                })
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// The definition maps, rebuilt on first read after a change.
    pub fn maps(&self) -> &Maps {
        self.maps.get_or_init(|| {
            let mut m = Maps::default();
            for f in self.iter() {
                if let Some(s) = f.symbols {
                    for l in &s.labels {
                        m.labels.entry(l.key.clone()).or_default().push(Loc {
                            rel: Utf8UnixPathBuf::from(f.rel),
                            line: l.line,
                        });
                    }
                    for d in &s.macros {
                        m.macros
                            .entry(d.name.clone())
                            .or_default()
                            .push(macro_def(f.rel, d));
                    }
                }
                for k in f.bib {
                    m.bib_entries.entry(k.key.clone()).or_default().push(Loc {
                        rel: Utf8UnixPathBuf::from(f.rel),
                        line: k.line,
                    });
                }
            }
            m
        })
    }
}

fn macro_def(rel: &str, d: &MacroAt) -> MacroDef {
    MacroDef {
        rel: Utf8UnixPathBuf::from(rel),
        line: d.line,
        command: d.command.clone(),
        params: d.params,
        body: d.body.clone(),
    }
}

/// The declarations of `src/lib/generated/index.ts`.
pub(crate) fn declarations(cfg: &ts_rs::Config) -> Vec<String> {
    vec![
        Source::decl(cfg),
        Loc::decl(cfg),
        MacroDef::decl(cfg),
        ProjectMacro::decl(cfg),
        search::Query::decl(cfg),
        search::Hit::decl(cfg),
        search::FileHits::decl(cfg),
        search::SearchResult::decl(cfg),
        search::FileMatch::decl(cfg),
        search::Ranked::decl(cfg),
        replace::ReplaceHunk::decl(cfg),
        replace::ReplaceFile::decl(cfg),
        replace::ReplacePreview::decl(cfg),
        replace::BufferEdit::decl(cfg),
        replace::ReplaceApplied::decl(cfg),
        definition::RefKind::decl(cfg),
        definition::RefAt::decl(cfg),
        definition::Definition::decl(cfg),
        definition::Lookup::decl(cfg),
        graph::GraphEdge::decl(cfg),
    ]
}
