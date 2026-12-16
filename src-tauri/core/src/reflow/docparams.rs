//! Document params in the article: the PDF's values into their stand-ins.
//!
//! The converter binding (`embed-runtime/tex/maleficium-interactive.sty.rhai`)
//! turns `\maleficiumparam{name}` in text and `\paramcontrol{name}` into
//! stand-ins whose text is a placeholder:
//!
//! ```html
//! <span class="ltx_text m-docparam m-docparam-NAME">0.5</span>
//! <span class="ltx_text m-paramcontrol m-paramcontrol-NAME">0</span>
//! ```
//!
//! [`apply`] writes the value the PDF typeset (the param's `shown`) into
//! each, so with scripts off the article reads as the PDF does; the reader
//! turns a control's stand-in into the control. A stand-in naming no
//! document param keeps its text and is named in the error.
//!
//! Like [`super::equations`], this reads latexml's own serialization, not
//! arbitrary HTML.

use crate::liveeq::Param;

/// The stand-in kinds, each a class token followed by `<kind>-<name>`.
const KINDS: [&str; 2] = ["m-docparam", "m-paramcontrol"];

/// `html` with every stand-in's text set to its param's shown value, or the
/// reason some could not be (with the others still filled in).
pub fn apply(html: &str, params: &[Param]) -> Result<String, (String, String)> {
    let mut out = String::with_capacity(html.len());
    let mut unknown: Vec<String> = Vec::new();
    let mut i = 0;
    while let Some((at, kind)) = next(&html[i..]) {
        let open = i + at;
        let name_at = open + prefix(kind).len();
        let Some(name_len) = html[name_at..].find('"') else {
            break;
        };
        let name = &html[name_at..name_at + name_len];
        let Some(gt) = html[name_at..].find('>') else {
            break;
        };
        let text_at = name_at + gt + 1;
        let Some(text_len) = html[text_at..].find("</span>") else {
            break;
        };
        out.push_str(&html[i..text_at]);
        match params.iter().find(|p| p.name == name) {
            Some(p) => out.push_str(&super::equations::text(&p.shown)),
            None => {
                if !unknown.iter().any(|u| u == name) {
                    unknown.push(name.to_string());
                }
                out.push_str(&html[text_at..text_at + text_len]);
            }
        }
        i = text_at + text_len;
    }
    out.push_str(&html[i..]);
    if unknown.is_empty() {
        Ok(out)
    } else {
        Err((
            out,
            format!(
                "the article names document params the PDF did not declare: {}",
                unknown.join(", ")
            ),
        ))
    }
}

fn prefix(kind: &str) -> String {
    format!("<span class=\"ltx_text {kind} {kind}-")
}

/// The first stand-in in `html`: its offset and kind.
fn next(html: &str) -> Option<(usize, &'static str)> {
    KINDS
        .iter()
        .filter_map(|k| html.find(&prefix(k)).map(|at| (at, *k)))
        .min_by_key(|(at, _)| *at)
}
