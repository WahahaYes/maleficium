//! Project search over the live index: text search and the file finder,
//! addressed by session root. Every result is root-relative and names the
//! source and revision of each file it read.

use crate::Core;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use mfw_project::live::{self, indexed_text};
use mfw_structure::ProjectMacro;
use mfw_structure::definition::{self, Lookup};
use mfw_structure::search::{self, FileMatch, Query, SearchResult};

/// Hits one search operation returns at most. On a very long line each hit
/// costs a walk along it.
pub const MAX_HITS: usize = 1000;
/// Hits one search operation returns by default.
pub const DEFAULT_HITS: usize = 100;
/// Files one finder query returns by default.
pub const MAX_FILE_MATCHES: usize = 50;

/// Search the project; files of `main_rel`'s document rank first.
pub fn search(
    cx: &Core,
    root_id: &str,
    q: &Query,
    main_rel: Option<&Utf8UnixPath>,
    max: usize,
) -> Result<SearchResult, String> {
    live::with(&cx.project(root_id)?, cx.indexes(), |l| {
        search::search(&l.index, q, main_rel.map(Utf8UnixPath::as_str), max)
    })?
}

/// The best files for a finder query.
pub fn find_files(
    cx: &Core,
    root_id: &str,
    query: &str,
    max: usize,
) -> Result<Vec<FileMatch>, String> {
    live::with(&cx.project(root_id)?, cx.indexes(), |l| {
        search::find_files(&l.index, query, max)
    })
}

/// Every macro the project defines, for rendering its math.
pub fn macros(cx: &Core, root_id: &str) -> Result<Vec<ProjectMacro>, String> {
    live::with(&cx.project(root_id)?, cx.indexes(), |l| {
        l.index.macro_list()
    })
}

/// Where the reference at a position is defined, `None` when it holds none. Inputs
/// resolve from `main_rel`'s folder, else from the root.
pub fn definition(
    cx: &Core,
    root_id: &str,
    at: &Position,
    main_rel: Option<&Utf8UnixPath>,
) -> Result<Option<Lookup>, String> {
    live::with(&cx.project(root_id)?, cx.indexes(), |l| {
        let text = match &at.text {
            Some(t) => t,
            None => indexed_text(l, &at.rel)?.0,
        };
        let line = text
            .lines()
            .nth(at.line.saturating_sub(1) as usize)
            .unwrap_or("");
        Ok(definition::ref_at(line, at.col)
            .map(|r| definition::lookup(&l.index, &r, main_rel.map(Utf8UnixPath::as_str))))
    })?
}

/// A 1-based line and UTF-16 column of a file: of `text`, its text as the
/// caller holds it, else as indexed.
pub struct Position {
    pub rel: Utf8UnixPathBuf,
    pub line: u32,
    pub col: u32,
    pub text: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn searches_a_granted_root_and_rejects_others() {
        let cx = &Core::default();
        let dir = mfw_project::test_scratch::dir("search");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("ch")).unwrap();
        std::fs::write(dir.join("main.tex"), "\\input{ch/a}\nneedle\n").unwrap();
        std::fs::write(dir.join("ch/a.tex"), "a needle here\n").unwrap();
        let canon = dunce::canonicalize(&dir).unwrap();
        cx.roots()
            .grant_root("search-t", &canon.to_string_lossy())
            .unwrap();
        let q = Query {
            pattern: "needle".into(),
            ..Default::default()
        };
        let r = search(
            cx,
            "search-t",
            &q,
            Some(Utf8UnixPath::new("main.tex")),
            MAX_HITS,
        )
        .unwrap();
        let files: Vec<&str> = r.files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(files, ["main.tex", "ch/a.tex"]);
        assert_eq!(
            find_files(cx, "search-t", "cha", 5).unwrap()[0].rel,
            "ch/a.tex"
        );
        assert!(search(cx, "nope", &q, None, 10).is_err());
        let at = |line, col, text: Option<&str>| {
            let at = Position {
                rel: "main.tex".into(),
                line,
                col,
                text: text.map(str::to_string),
            };
            definition(cx, "search-t", &at, Some(Utf8UnixPath::new("main.tex"))).unwrap()
        };
        assert_eq!(at(1, 3, None).unwrap().definitions[0].rel, "ch/a.tex");
        // The text the caller holds is read in place of the saved file.
        let unsaved = Some("plain words\nsee \\input{ch/a}\n");
        assert_eq!(at(2, 8, unsaved).unwrap().definitions[0].rel, "ch/a.tex");
        assert!(at(1, 3, unsaved).is_none());
    }

    /// Budget pin: a regex search over a synthetic 3000-file project.
    #[test]
    fn budget_regex_search() {
        let cx = &Core::default();
        let dir = mfw_project::test_scratch::dir("search-budget");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in 0..3000 {
            let body = format!(
                "\\section{{S{n}}}\\label{{sec:{n}}}\n{}See \\ref{{sec:{}}}.\n",
                "Lorem ipsum dolor sit amet, consectetur adipiscing elit.\n".repeat(40),
                n / 2
            );
            std::fs::write(dir.join(format!("f{n:04}.tex")), body).unwrap();
        }
        let canon = dunce::canonicalize(&dir).unwrap();
        cx.roots()
            .grant_root("search-budget", &canon.to_string_lossy())
            .unwrap();
        live::open(&cx.project("search-budget").unwrap(), cx.indexes()).unwrap();
        live::set_watched(cx.indexes(), "search-budget", true).unwrap();
        let q = Query {
            pattern: r"\\ref\{sec:\d+\}".into(),
            regex: true,
            ..Default::default()
        };
        let t = Instant::now();
        let r = search(cx, "search-budget", &q, None, MAX_HITS).unwrap();
        let ms = t.elapsed().as_millis();
        println!(
            "search budget: regex over {} files, {} hits (+{} capped) in {ms} ms",
            r.searched, r.hits, r.truncated
        );
        assert_eq!(r.hits as usize + r.truncated as usize, 3000);
        assert!(ms < 3_000, "regex search {ms} ms over the 3 s cap");
        let t = Instant::now();
        let f = find_files(cx, "search-budget", "f29", MAX_FILE_MATCHES).unwrap();
        println!(
            "search budget: finder over 3000 files in {} ms",
            t.elapsed().as_millis()
        );
        assert!(!f.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
