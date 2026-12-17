use super::*;

const OFF: &str = "<span class=\"ltx_text m-flag m-flag-contents-off\"></span>";
const WIDE: &str = "<span class=\"ltx_text m-flag m-flag-measure-wide\"></span>";
const PDFNOTE_OFF: &str = "<span class=\"ltx_text m-flag m-flag-pdfnote-off\"></span>";

/// Each case: the html scanned, the flags it resolves to (contents, pdf
/// note, measure), the html left (`None`: unchanged) and the words of its one
/// warning (none when empty).
#[test]
fn markers_resolve_to_flags_and_are_stripped_or_warned() {
    use Contents::{Left, Off, Top};
    use Measure::{Default, Wide};
    let span = |c: &str| format!("<span class=\"m-flag m-flag-{c}\"></span>");
    type Case = (
        String,
        (Contents, bool, Measure),
        Option<&'static str>,
        &'static [&'static str],
    );
    let cases: Vec<Case> = vec![
        // No markers: the defaults, nothing changed.
        ("<article class=\"ltx_document\"><p>Text.</p></article>".into(), (Left, true, Default), None, &[]),
        (format!("<article><p>One.</p>{OFF}{PDFNOTE_OFF}<p>Two.</p>{WIDE}</article>"), (Off, false, Wide), Some("<article><p>One.</p><p>Two.</p></article>"), &[]),
        (span("pdfnote-on"), (Left, true, Default), Some(""), &[]),
        (span("pdfnote-off"), (Left, false, Default), Some(""), &[]),
        (span("pdfnote-sideways"), (Left, true, Default), Some(""), &["m-flag-pdfnote-sideways", "default"]),
        // The last valid marker of each kind wins.
        (format!("{PDFNOTE_OFF}{}{PDFNOTE_OFF}", span("pdfnote-on")), (Left, false, Default), Some(""), &[]),
        (span("contents-off") + &span("measure-narrow") + &span("contents-top") + &span("measure-default"), (Top, true, Default), Some(""), &[]),
        // A hostile token votes nothing; the later valid one still applies.
        (format!("<article><p>One.</p>{}{OFF}</article>", span("contents-sideways")), (Off, true, Default), Some("<article><p>One.</p></article>"), &["m-flag-contents-sideways"]),
        ("<p>A.</p><span class=\"m-flag\"></span><p>B.</p>".into(), (Left, true, Default), Some("<p>A.</p><p>B.</p>"), &["names no flag"]),
        // A non-empty marker never votes and keeps its text.
        (format!("<p>A.</p><span class=\"m-flag m-flag-contents-off\">kept</span>{WIDE}"), (Left, true, Wide), Some("<p>A.</p>kept"), &["holds text"]),
        ("<p>A.</p><span class=\"m-flag m-flag-contents-off\">".into(), (Left, true, Default), None, &["unclosed"]),
        // Markers in comments and raw text are inert.
        (format!("<!-- {} --><script>var m = '{}';</script><p>Text.</p>", span("contents-off"), span("measure-wide")), (Left, true, Default), None, &[]),
        // Quoted brackets in attributes do not confuse the scan.
        ("<p title=\"a < b\">One.</p><span class=\"m-flag m-flag-contents-off\" data-x=\"a>b\"></span>".into(), (Off, true, Default), Some("<p title=\"a < b\">One.</p>"), &[]),
    ];
    for (html, flags, left, warns) in cases {
        let s = scan(&html);
        let f = (s.flags.contents, s.flags.pdf_note, s.flags.measure);
        assert_eq!(f, flags, "{html}");
        assert_eq!(s.html, left.unwrap_or(&html), "{html}");
        assert_eq!(
            s.warnings.len(),
            usize::from(!warns.is_empty()),
            "{html}: {:?}",
            s.warnings
        );
        assert!(
            warns.iter().all(|w| s.warnings[0].contains(w)),
            "{html}: {:?}",
            s.warnings
        );
    }
}

#[test]
fn measure_tokens_map_to_closed_widths() {
    assert_eq!(Measure::Narrow.token(), "narrow");
    assert_eq!(Measure::Default.token(), "default");
    assert_eq!(Measure::Wide.token(), "wide");
    assert_eq!(Measure::Narrow.width(), Some("56ch"));
    assert_eq!(Measure::Default.width(), None);
    assert_eq!(Measure::Wide.width(), Some("80ch"));
    assert_eq!(Measure::Full.width(), Some("100%"));
    assert_eq!(Measure::Full.token(), "full");
}
