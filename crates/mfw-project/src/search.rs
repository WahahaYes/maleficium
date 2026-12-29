//! Project search over the live index: text search and the file finder,
//! of an open project. Every result is root-relative and names the
//! source of each file it read.

use crate::Project;
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use crate::live::{self, indexed_text};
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
    p: &Project,
    q: &Query,
    main_rel: Option<&Utf8UnixPath>,
    max: usize,
) -> Result<SearchResult, String> {
    live::with(p, |l| {
        search::search(&l.index, q, main_rel.map(Utf8UnixPath::as_str), max)
    })
}

/// The best files for a finder query.
pub fn find_files(p: &Project, query: &str, max: usize) -> Vec<FileMatch> {
    live::with(p, |l| search::find_files(&l.index, query, max))
}

/// Every macro the project defines, for rendering its math.
pub fn macros(p: &Project) -> Vec<ProjectMacro> {
    live::with(p, |l| l.index.macro_list())
}

/// Where the reference at a position is defined, `None` when it holds none. Inputs
/// resolve from `main_rel`'s folder, else from the root.
pub fn definition(
    p: &Project,
    at: &Position,
    main_rel: Option<&Utf8UnixPath>,
) -> Result<Option<Lookup>, String> {
    live::with(p, |l| {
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
    })
}

/// A 1-based line and UTF-16 column of a file: of `text`, its text as the
/// caller holds it, else as indexed.
pub struct Position {
    pub rel: Utf8UnixPathBuf,
    pub line: u32,
    pub col: u32,
    pub text: Option<String>,
}
