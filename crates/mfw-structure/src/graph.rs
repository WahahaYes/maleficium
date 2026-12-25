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

    /// `(rel, text)` of every reachable file the index holds text for.
    pub fn texts<'a>(
        &'a self,
        index: &'a ProjectIndex,
    ) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.files.iter().filter_map(|rel| {
            index
                .get(rel)
                .and_then(|f| f.text)
                .map(|t| (rel.as_str(), t))
        })
    }

    /// Content revision over the reachable texts, then `extra` in order.
    pub fn revision(&self, index: &ProjectIndex, extra: &[(&str, &str)]) -> String {
        crate::revision(self.texts(index).chain(extra.iter().copied()))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Disk;

    #[test]
    fn join_rel_stays_inside_the_root() {
        assert_eq!(
            join_rel("paper", "chapters/a.tex").as_deref(),
            Some("paper/chapters/a.tex")
        );
        assert_eq!(join_rel("paper", "../x.tex").as_deref(), Some("x.tex"));
        assert_eq!(join_rel("", "../x.tex"), None);
        assert_eq!(join_rel("", "/etc/passwd"), None);
    }

    #[test]
    fn walks_inputs_from_the_main_dir_in_graph_order() {
        let mut i = ProjectIndex::new();
        let put = |i: &mut ProjectIndex, r: &str, t: &str| i.set_disk(r, Disk::Text(t.into()));
        put(
            &mut i,
            "p/main.tex",
            "\\input{ch/a}\n\\input{ch/b.1}\n\\input{missing}\n\\input{../../x}",
        );
        put(&mut i, "p/ch/a.tex", "\\input{ch/a}\\input{ch/c}");
        put(&mut i, "p/ch/b.1.tex", "b");
        put(&mut i, "p/ch/c.tex", "c");
        let d = Document::walk(&i, "p/main.tex");
        assert_eq!(
            d.files,
            [
                "p/main.tex",
                "p/ch/a.tex",
                "p/ch/b.1.tex",
                "p/missing.tex",
                "p/ch/c.tex"
            ]
        );
        assert!(d.edges.iter().any(|e| e.external && e.target == "../../x"));
        assert_eq!(d.texts(&i).count(), 4);
        assert!(!d.from_buffer(&i));
        i.set_overlay("p/ch/b.1.tex", Some("edited".into()));
        assert!(d.from_buffer(&i));
    }

    /// The engine tries the very name an `\input` gives before it adds `.tex`.
    #[test]
    fn an_input_is_the_file_the_engine_reads() {
        let mut i = ProjectIndex::new();
        for rel in [
            "p/a.1.tex",
            "p/both",
            "p/both.tex",
            "p/both.v2",
            "p/both.v2.tex",
            "p/b.tikz",
        ] {
            i.set_disk(rel, Disk::Text("x".into()));
        }
        for (command, target, to) in [
            ("input", "a.1", "p/a.1.tex"),
            ("input", "./a.1.tex", "p/a.1.tex"),
            ("subfile", "a.1", "p/a.1.tex"),
            ("input", "both", "p/both"),
            ("input", "both.v2", "p/both.v2"),
            ("include", "both.v2", "p/both.v2.tex"),
            ("include", "a.1.tex", "p/a.1.tex"),
            ("input", "b.tikz", "p/b.tikz"),
            ("input", "gone", "p/gone.tex"),
            ("input", "gone.tikz", "p/gone.tikz"),
        ] {
            let got = resolve_input(&i, "p", command, target);
            assert_eq!(got.as_deref(), Some(to), "{command} {target}");
        }
    }
}
