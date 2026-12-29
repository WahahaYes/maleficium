//! Shared scanning helpers: comment blanking and offset → line lookup.

/// Blank every `%` comment (an unescaped `%` to end of line) with spaces.
/// Byte length is preserved, so offsets into the result are offsets into
/// the source.
pub(crate) fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        match comment_start(line) {
            Some(i) => {
                out.push_str(&line[..i]);
                for b in line[i..].bytes() {
                    out.push(if b == b'\n' { '\n' } else { ' ' });
                }
            }
            None => out.push_str(line),
        }
    }
    out
}

/// Byte index of the first comment `%` in `line`: a backslash escapes the
/// byte after it, so `\%` is text and `\\%` starts a comment.
fn comment_start(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'%' => return Some(i),
            _ => i += 1,
        }
    }
    None
}

/// Line starts (byte offsets) of `text`.
pub(crate) fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect()
}

/// 1-based line numbers for byte offsets.
pub(crate) struct Lines {
    starts: Vec<usize>,
}

impl Lines {
    pub(crate) fn new(text: &str) -> Self {
        Lines {
            starts: line_starts(text),
        }
    }

    pub(crate) fn line_of(&self, offset: usize) -> u32 {
        // A display line number: saturates.
        u32::try_from(self.starts.partition_point(|&s| s <= offset)).unwrap_or(u32::MAX)
    }
}

/// Last path segment, or the whole string when it has none.
pub(crate) fn base_name(p: &str) -> &str {
    match p.rsplit('/').next() {
        Some(s) if !s.is_empty() => s,
        _ => p,
    }
}
