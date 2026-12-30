//! The document as the engine sees it from a main file: every file
//! reachable over `\input`/`\include`/`\subfile` edges, resolved against the
//! main file's directory (the directory the engine runs in).

use std::collections::{HashSet, VecDeque};

use serde::Serialize;
use ts_rs::TS;

use crate::ProjectIndex;

/// One input edge.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GraphEdge {
    pub from: String,
    pub line: u32,
    pub command: String,
    /// The argument as written.
    pub target: String,
    /// Root-relative file it resolves to; `None` when `external`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub to: Option<String>,
    pub external: bool,
}

/// Lexically join `target` onto root-relative `dir`; `None` when it is
/// absolute or climbs past the root.
pub fn join_rel(dir: &str, target: &str) -> Option<String> {
    if target.starts_with('/') || target.contains('\0') {
        return None;
    }
    let mut out: Vec<&str> = Vec::new();
    for part in dir.split('/').chain(target.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            s => out.push(s),
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out.join("/"))
    }
}

/// Directory part of a root-relative path (`""` at the root).
pub(crate) fn dir_of(rel: &str) -> &str {
    rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

/// Where an input edge written in the document of `main_dir` points, by the
/// engine's rule: `\include` reads the name with `.tex`, written or added;
/// `\input`/`\subfile` read the file of that very name, else the one with
/// `.tex` added. When neither is there, `.tex` is added to a name with no
/// extension.
pub(crate) fn resolve_input(
    index: &ProjectIndex,
    main_dir: &str,
    command: &str,
    target: &str,
) -> Option<String> {
    if command == "include" {
        let name = target.strip_suffix(".tex").unwrap_or(target);
        return join_rel(main_dir, &format!("{name}.tex"));
    }
    let named = join_rel(main_dir, target)?;
    let with_tex = join_rel(main_dir, &format!("{target}.tex"))?;
    let is_file = |rel: &str| index.get(rel).is_some();
    let exact = is_file(&named) || !is_file(&with_tex) && !crate::files::ext_of(&named).is_empty();
    Some(if exact { named } else { with_tex })
}

/// The reachable files of one main file, in graph (breadth-first) order.
#[derive(Debug, Clone)]
pub struct Document {
    pub main: String,
    pub main_dir: String,
    /// Graph order. A file the index does not hold is still listed.
    pub files: Vec<String>,
    pub edges: Vec<GraphEdge>,
}

impl Document {
    pub fn walk(index: &ProjectIndex, main: &str) -> Document {
        let main_dir = dir_of(main).to_string();
        let mut doc = Document {
            main: main.to_string(),
            main_dir,
            files: Vec::new(),
            edges: Vec::new(),
        };
        let mut seen: HashSet<String> = HashSet::from([main.to_string()]);
        let mut queue = VecDeque::from([main.to_string()]);
        while let Some(rel) = queue.pop_front() {
            if let Some(s) = index.get(&rel).and_then(|f| f.symbols) {
                for input in &s.inputs {
                    let to = resolve_input(index, &doc.main_dir, &input.command, &input.target);
                    if let Some(to) = &to
                        && seen.insert(to.clone())
                    {
                        queue.push_back(to.clone());
                    }
                    doc.edges.push(GraphEdge {
                        from: rel.clone(),
                        line: input.line,
                        command: input.command.clone(),
                        target: input.target.clone(),
                        external: to.is_none(),
                        to,
                    });
                }
            }
            doc.files.push(rel);
        }
        doc
    }

    /// True when a reachable file's text came from a buffer.
    pub fn from_buffer(&self, index: &ProjectIndex) -> bool {
        self.files.iter().any(|r| {
            index
                .get(r)
                .is_some_and(|f| f.source == crate::Source::Buffer)
        })
    }
}
