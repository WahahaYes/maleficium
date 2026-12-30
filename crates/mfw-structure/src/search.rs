//! Text search over the index, and the fuzzy file-name scorer behind the
//! file finder.
//!
//! Matches are found over each file's whole text (a pattern may span lines)
//! and reported by start line. Files reachable from the main file come
//! first, in graph order; the rest follow by path; hits within a file by
//! position. Columns are UTF-16 code units, the editor's offsets.

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use typed_path::Utf8UnixPathBuf;

use crate::graph::Document;
use crate::text::line_starts;
use crate::{ProjectIndex, Source};

/// What to search for.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, TS,
)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Query {
    pub pattern: String,
    /// Treat `pattern` as a regular expression (else literal text).
    #[serde(default)]
    pub regex: bool,
    #[serde(default)]
    pub case_sensitive: bool,
    /// Only matches with no word character on either side.
    #[serde(default)]
    pub whole_word: bool,
}

/// One match: where it starts, and its line as context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    /// 1-based line the match starts on.
    pub line: u32,
    /// UTF-16 column of the match start within `preview`'s line.
    pub col: u32,
    /// UTF-16 length of the match on that line (clipped at the line end).
    pub len: u32,
    /// The line the match starts on, without its newline, capped at
    /// `PREVIEW_MAX` bytes around the match.
    pub preview: String,
    /// UTF-16 offset of `preview` within its line (non-zero when clipped).
    pub preview_col: u32,
}

/// The hits in one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileHits {
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
    pub source: Source,
    pub hits: Vec<Hit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub files: Vec<FileHits>,
    /// Hits returned across `files`.
    pub hits: u32,
    /// Hits past the cap, not returned.
    pub truncated: u32,
    /// Files whose text was searched.
    pub searched: u32,
    /// Listed files with no text to search (binary, too large, …).
    pub unsearched: u32,
}

/// Longest preview line kept, in bytes.
pub(crate) const PREVIEW_MAX: usize = 240;

/// Compile a query into a regex.
pub fn compile(q: &Query) -> Result<Regex, String> {
    if q.pattern.is_empty() {
        return Err("empty search pattern".into());
    }
    let src = if q.regex {
        q.pattern.clone()
    } else {
        regex::escape(&q.pattern)
    };
    RegexBuilder::new(&src)
        .case_insensitive(!q.case_sensitive)
        .multi_line(true)
        .size_limit(1 << 22)
        .build()
        .map_err(|e| format!("invalid pattern: {}", e))
}

fn is_word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// Byte ranges of every non-empty match of `re` in `text`, filtered to
/// whole words when asked.
pub fn matches(re: &Regex, text: &str, whole_word: bool) -> Vec<(usize, usize)> {
    re.find_iter(text)
        .filter(|m| m.start() < m.end())
        .filter(|m| {
            !whole_word
                || (!is_word(text[..m.start()].chars().next_back())
                    && !is_word(text[m.end()..].chars().next()))
        })
        .map(|m| (m.start(), m.end()))
        .collect()
}

/// UTF-16 length of `s`, saturating at `u32::MAX`.
fn utf16_len(s: &str) -> u32 {
    u32::try_from(s.encode_utf16().count()).unwrap_or(u32::MAX)
}

/// Where a match sits on its start line: 1-based line, UTF-16 column and
/// length, the line (without newline or CR), and the match's byte range
/// within that line (clipped at the line end).
pub(crate) fn hit_parts<'a>(
    text: &'a str,
    starts: &[usize],
    (s, e): (usize, usize),
) -> (u32, u32, u32, &'a str, usize, usize) {
    let li = starts.partition_point(|&x| x <= s) - 1;
    let ls = starts[li];
    let le = text[ls..].find('\n').map(|n| ls + n).unwrap_or(text.len());
    let le_trim = if le > ls && text.as_bytes()[le - 1] == b'\r' {
        le - 1
    } else {
        le
    };
    let line = &text[ls..le_trim];
    let ms = (s - ls).min(line.len());
    let me = (e.min(le_trim)).saturating_sub(ls).max(ms);
    (
        // A display line number: saturates.
        u32::try_from(li).unwrap_or(u32::MAX).saturating_add(1),
        utf16_len(&line[..ms]),
        utf16_len(&line[ms..me]),
        line,
        ms,
        me,
    )
}

/// The byte range of `line` a preview shows: all of it, or on a long line at
/// most `PREVIEW_MAX` bytes around the match that starts at `ms`.
pub(crate) fn preview_range(line: &str, ms: usize) -> (usize, usize) {
    if line.len() <= PREVIEW_MAX {
        return (0, line.len());
    }
    let from = line.floor_char_boundary(ms.saturating_sub(PREVIEW_MAX / 3));
    (from, line.floor_char_boundary(from + PREVIEW_MAX))
}

fn hit_at(text: &str, starts: &[usize], m: (usize, usize)) -> Hit {
    let (line_no, col, len, line, ms, _) = hit_parts(text, starts, m);
    let (from, to) = preview_range(line, ms);
    Hit {
        line: line_no,
        col,
        len,
        preview: line[from..to].to_string(),
        preview_col: utf16_len(&line[..from]),
    }
}

/// Paths in search order: the main file's document first, then the rest.
pub(crate) fn ordered<'a>(index: &'a ProjectIndex, main: Option<&str>) -> Vec<&'a str> {
    let mut out: Vec<&str> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Some(main) = main {
        for rel in Document::walk(index, main).files {
            if let Some(f) = index.get(&rel)
                && seen.insert(f.rel)
            {
                out.push(f.rel);
            }
        }
    }
    for f in index.iter() {
        if seen.insert(f.rel) {
            out.push(f.rel);
        }
    }
    out
}

/// Search every indexed text, returning at most `max` hits.
pub fn search(
    index: &ProjectIndex,
    q: &Query,
    main: Option<&str>,
    max: usize,
) -> Result<SearchResult, String> {
    let re = compile(q)?;
    // Capping at the u32 range keeps out.hits (at most max) countable.
    let max = max.min(u32::MAX as usize);
    let mut out = SearchResult {
        files: Vec::new(),
        hits: 0,
        truncated: 0,
        searched: 0,
        unsearched: 0,
    };
    for rel in ordered(index, main) {
        let Some(f) = index.get(rel) else { continue };
        let Some(text) = f.text else {
            out.unsearched += 1;
            continue;
        };
        out.searched += 1;
        let found = matches(&re, text, q.whole_word);
        if found.is_empty() {
            continue;
        }
        let room = max.saturating_sub(out.hits as usize);
        // A display count: saturates.
        let left_out = u32::try_from(found.len().saturating_sub(room)).unwrap_or(u32::MAX);
        out.truncated = out.truncated.saturating_add(left_out);
        if room == 0 {
            continue;
        }
        let starts = line_starts(text);
        let hits: Vec<Hit> = found
            .into_iter()
            .take(room)
            .map(|m| hit_at(text, &starts, m))
            .collect();
        // necro-allow rust/lossy-cast: hits.len() <= room = max - out.hits, and max is capped at u32::MAX above
        out.hits += hits.len() as u32;
        out.files.push(FileHits {
            rel: Utf8UnixPathBuf::from(rel),
            source: f.source,
            hits,
        });
    }
    Ok(out)
}

/// A file the finder offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileMatch {
    #[ts(as = "String")]
    pub rel: Utf8UnixPathBuf,
    pub score: i32,
    /// UTF-16 positions in `rel` of the query's characters, for highlighting.
    pub positions: Vec<u32>,
}

/// Fuzzy score of `query` against a path: every query character must appear
/// in order (case-insensitive). Consecutive runs, starts of path segments
/// and words, and matches in the file name score higher; longer paths score
/// slightly lower. `None` when the query does not match.
fn fuzzy_score(query: &str, rel: &str) -> Option<(i32, Vec<u32>)> {
    let q: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if q.is_empty() {
        return Some((0, Vec::new()));
    }
    let name_start = rel.rfind('/').map(|i| i + 1).unwrap_or(0);
    let chars: Vec<(usize, char)> = rel.char_indices().collect();
    let mut qi = 0;
    let mut score = 0i32;
    let mut positions = Vec::new();
    let mut prev: Option<usize> = None;
    for (ci, &(bi, c)) in chars.iter().enumerate() {
        if qi == q.len() {
            break;
        }
        if c.to_lowercase().eq(std::iter::once(q[qi])) {
            let mut s = 1;
            if prev == Some(ci.wrapping_sub(1)) {
                s += 12;
            }
            let before = if ci == 0 { None } else { Some(chars[ci - 1].1) };
            if matches!(before, None | Some('/')) {
                s += 8;
            } else if matches!(before, Some('_' | '-' | '.' | ' '))
                || (before.is_some_and(char::is_lowercase) && c.is_uppercase())
            {
                s += 4;
            }
            if bi >= name_start {
                s += 2;
            }
            score += s;
            positions.push(utf16_len(&rel[..bi]));
            prev = Some(ci);
            qi += 1;
        }
    }
    if qi < q.len() {
        return None;
    }
    // A path longer than i32::MAX ranks last: saturates.
    let len = i32::try_from(rel.len()).unwrap_or(i32::MAX);
    Some((score.saturating_mul(16).saturating_sub(len), positions))
}

/// One ranked item of a caller's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Ranked {
    /// Position in the list the caller passed.
    pub index: u32,
    pub score: i32,
    /// UTF-16 positions of the query's characters, for highlighting.
    pub positions: Vec<u32>,
}

/// Rank any list of names by the finder's fuzzy score, best first (ties
/// keep list order); non-matches are dropped.
pub fn rank(query: &str, items: &[String], max: usize) -> Vec<Ranked> {
    let mut out: Vec<Ranked> = items
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            // An item past u32::MAX has no index to report: dropped.
            let index = u32::try_from(i).ok()?;
            fuzzy_score(query, s).map(|(score, positions)| Ranked {
                index,
                score,
                positions,
            })
        })
        .collect();
    out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.index.cmp(&b.index)));
    out.truncate(max);
    out
}

/// The best `max` files for a finder query, best first (ties by path).
pub fn find_files(index: &ProjectIndex, query: &str, max: usize) -> Vec<FileMatch> {
    let mut out: Vec<FileMatch> = index
        .iter()
        .filter_map(|f| {
            fuzzy_score(query, f.rel).map(|(score, positions)| FileMatch {
                rel: Utf8UnixPathBuf::from(f.rel),
                score,
                positions,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.rel.as_str().cmp(b.rel.as_str()))
    });
    out.truncate(max);
    out
}
