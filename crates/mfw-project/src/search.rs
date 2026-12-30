//! Project search over the live index: text search and the file finder,
//! of an open project. Every result is root-relative and names the
//! source of each file it read.

use crate::{Project, fs};
use typed_path::Utf8UnixPath;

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

/// Where the reference in the file `rel` at `line` (1-based) and `col` (UTF-16) is
/// defined, `None` when there is none. Inputs resolve from `main_rel`'s folder,
/// else from the root.
pub fn definition(
    p: &Project,
    rel: &Utf8UnixPath,
    (line, col): (u32, u32),
    main_rel: Option<&Utf8UnixPath>,
) -> Result<Option<Lookup>, String> {
    let rel = fs::rel_to(&p.root, &fs::resolve_in(p, rel.as_str())?)?;
    live::with(p, |l| {
        let (text, _) = indexed_text(l, &rel)?;
        let line = text.lines().nth(line.saturating_sub(1) as usize);
        Ok(definition::ref_at(line.unwrap_or(""), col)
            .map(|r| definition::lookup(&l.index, &r, main_rel.map(Utf8UnixPath::as_str))))
    })
}
