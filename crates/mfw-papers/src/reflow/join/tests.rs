use super::*;

/// The binding's placeholder for one `\interactive`.
const SPAN: &str = "<span class=\"ltx_text m-widget\"></span>";

/// A sidecar with one record per id.
fn sidecar(ids: &[&str]) -> String {
    let mut s = String::from("mfw 2\n");
    for id in ids {
        s.push_str(&format!(
            "widget|{id}|widgets/{id}/|||figures/{id}.png|| Alt for {id}\nsize|{id}|1pt|1pt|1pt\n"
        ));
    }
    s
}

fn page(body: &str) -> String {
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><title>T</title></head><body>\n<article class=\"ltx_document\">\n{body}\n</article></body></html>"
    )
}

fn ids(j: &[Joined]) -> Vec<&str> {
    j.iter().map(|j| j.id.as_str()).collect()
}

/// [`join`] against the widgets of a sidecar.
fn join_sidecar(html: &str, sidecar: &str) -> Result<Vec<Joined>, JoinError> {
    join(
        html,
        &crate::widgets::Paper::parse(sidecar).unwrap().widgets,
    )
}

#[test]
fn more_placeholders_than_records_is_refused_with_both_counts() {
    let html = page(&format!("<p>{SPAN}{SPAN}</p>"));
    let e = join_sidecar(&html, &sidecar(&["only"])).unwrap_err();
    assert_eq!(
        e,
        JoinError::CountMismatch {
            placeholders: 2,
            records: 1
        }
    );
    assert!(e.to_string().contains("2 widget placeholders"));
    assert!(e.to_string().contains("records 1"));
}

#[test]
fn widgets_inside_figures_nested_blocks_and_inline_markup_count() {
    let html = page(&format!(
        concat!(
            "<figure class=\"ltx_figure\"><figcaption>c</figcaption><p>{a}</p></figure>\n",
            "<figure class=\"ltx_figure\"><p class=\"ltx_p ltx_minipage\" style=\"width:138.0pt;\">{b}</p></figure>\n",
            "<p>Text <span class=\"ltx_text ltx_font_bold\">bold {c}</span> and <em>{d}</em>.</p>\n",
            "<span class=\"ltx_note ltx_role_footnote\"><span class=\"ltx_note_outer\"><span class=\"ltx_note_content\">in note {e}</span></span></span>"
        ),
        a = SPAN,
        b = SPAN,
        c = SPAN,
        d = SPAN,
        e = SPAN,
    ));
    let rows = ["a", "b", "c", "d", "e"];
    let j = join_sidecar(&html, &sidecar(&rows)).unwrap();
    assert_eq!(ids(&j), ["a", "b", "c", "d", "e"]);
    let out = apply(&html, &j).unwrap();
    assert!(out.contains("bold <!--mount:c--></span>"));
    assert!(out.contains("<em><!--mount:d--></em>"));
    assert!(out.contains("in note <!--mount:e--></span>"));
}

#[test]
fn placeholder_lookalikes_in_text_code_comments_and_attributes_do_not_count() {
    let lookalike = "<span class=\"ltx_text m-widget\"></span>";
    let escaped = lookalike.replace('<', "&lt;").replace('>', "&gt;");
    let html = page(&format!(
        concat!(
            "<p>The macro emits {esc} in the output.</p>\n",
            "<pre class=\"ltx_verbatim\">{esc}</pre>\n",
            "<code class=\"ltx_verbatim\">{esc}</code>\n",
            "<!-- {raw} -->\n",
            "<script>var s = '{raw}';</script>\n",
            "<style>/* {raw} */</style>\n",
            "<img alt='{raw}' src=\"x.png\">\n",
            "<a title=\"a > b {raw}\" href=\"#\">link</a>\n",
            "<span class=\"ltx_text m-widgets\"></span>\n",
            "<span class=\"x-m-widget\"></span>\n",
            "<div class=\"m-widget\"></div>\n",
            "<p>{real}</p>"
        ),
        esc = escaped,
        raw = lookalike,
        real = SPAN,
    ));
    let p = extract_placeholders(&html).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(&html[p[0].start..p[0].end], SPAN);
}

#[test]
fn class_tokens_and_quoting_variants_are_read() {
    for tag in [
        "<span class='m-widget'></span>",
        "<span id=\"x\" class=\"ltx_text m-widget\" ></span>",
        "<SPAN CLASS=\"m-widget\"> \n</SPAN>",
        "<span class=\"m-widget\" data-k=m-widget-model></span>",
    ] {
        let p = extract_placeholders(&format!("<p>{tag}</p>")).unwrap();
        assert_eq!(p.len(), 1, "{tag}");
    }
}

#[test]
fn unreadable_placeholders_are_malformed_not_skipped() {
    for (html, why) in [
        (
            "<p><span class=\"m-widget\">alt text</span></p>",
            "not empty",
        ),
        (
            "<p><span class=\"m-widget\">定理定理</span></p>",
            "not empty",
        ),
        ("<p><span class=\"m-widget\" /></p>", "self-closed"),
        ("<p><span class=\"m-widget\"", "not empty"),
    ] {
        match extract_placeholders(html) {
            Err(JoinError::Malformed { offset, reason }) => {
                assert_eq!(offset, 3, "{html}");
                assert!(reason.contains(why), "{html}: {reason}");
            }
            other => panic!("{html}: {other:?}"),
        }
    }
}

#[test]
fn apply_refuses_placeholders_from_another_document() {
    let html = page(&format!("<p>{SPAN}</p>"));
    let j = join_sidecar(&html, &sidecar(&["m"])).unwrap();
    assert_eq!(apply("<p>short</p>", &j), Err(JoinError::Stale));
}
