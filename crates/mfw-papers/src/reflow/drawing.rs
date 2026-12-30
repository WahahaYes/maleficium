//! The TikZ drawings of a page, inline SVG in the converted document.

use dom_query::NodeRef;

/// Fits a drawing to the page. One in a line of text takes the text's colour for
/// its ink, the colour of what its author gave none, unless it fills a shape,
/// on which the ink may lie. Any other keeps its ink, and gets the paper's
/// colour behind it. A drawing of less than two lines is in a line of a figure's
/// text too; a larger one there stands alone.
pub fn place(svg: &NodeRef) {
    apply_scale(svg);
    let is_small = ["width", "height"].iter().all(|side| {
        let size = svg.attr(side).and_then(|v| v.parse::<f64>().ok());
        size.is_some_and(|size| size < 40.0)
    });
    join_text(svg, is_small);

    let ink = svg.attr_or("color", "#000000");
    let (mut has_ink, mut has_fill) = (!svg.find(&["foreignObject"]).is_empty(), false);
    for path in svg.descendants().iter().filter(|n| n.has_name("path")) {
        let style = path.attr_or("style", "");
        for paint in ["fill", "stroke"] {
            let colour = path.ancestors(None).iter().find_map(|g| g.attr(paint));
            if colour.is_some() && !style.contains(&format!("{paint}:none")) {
                let is_ink = colour == Some(ink.clone());
                has_ink |= is_ink;
                has_fill |= !is_ink && paint == "fill";
            }
        }
    }
    let in_text = !svg.is(":is(figure, .ltx_para, .ltx_flex_cell) > .ltx_inline-block > svg")
        && (is_small || !svg.is(".ltx_figure svg:not(figcaption svg)"));
    if in_text && !has_fill {
        svg.remove_attr("color");
        for part in svg.descendants() {
            for paint in ["fill", "stroke"] {
                if part.attr(paint).as_ref() == Some(&ink) {
                    part.set_attr(paint, "currentColor");
                }
            }
        }
    } else {
        // Its labels are the page's text otherwise.
        svg.set_attr("color", &ink);
        if !in_text && has_ink {
            svg.add_class("m-drawing");
        }
    }
}

/// Puts a drawing that starts a line of text into it: latexml has it before the
/// paragraph, and in a figure in a row of its own. A larger one only starts a
/// paragraph that is not set apart. Outside a figure, one centred in a box stands
/// above its label.
fn join_text(svg: &NodeRef, is_small: bool) {
    let starts_text = ".ltx_para > * > svg:not(.ltx_centering, [class*=ltx_align])";
    let above = ".ltx_minipage > * > .ltx_centering";
    let joins = svg.is(starts_text) || is_small && (svg.is(".ltx_figure svg") || !svg.is(above));
    let Some(holder) = svg
        .parent()
        .filter(|p| joins && p.has_class("ltx_inline-block"))
    else {
        return;
    };
    let next = holder.next_element_sibling();
    let cell = holder
        .parent()
        .filter(|p| p.is(".ltx_flex_cell") && p.element_children().len() == 1);
    let row_end = cell
        .and_then(|c| c.next_element_sibling())
        .filter(|n| n.is(".ltx_flex_break"));
    let below = row_end.and_then(|end| end.next_element_sibling()?.first_element_child());
    let Some(text) = next.or(below).filter(|n| n.is(".ltx_p")) else {
        return;
    };
    if !text.text().starts_with([',', '.', ':', ';', '!', '?', ')']) {
        text.prepend_html(" ");
    }
    text.prepend_child(&holder);
    if let (Some(cell), Some(row_end)) = (cell, row_end) {
        cell.remove_from_parent();
        row_end.remove_from_parent();
    }
}

/// Gives a drawing the size that `\resizebox` and `\scalebox` around it alone
/// scale it to: the page leaves boxes as they are.
fn apply_scale(svg: &NodeRef) {
    while let [holder, inner, outer] = &svg.ancestors(Some(3))[..]
        && inner.is(".ltx_transformed_inner:not([style*='rotate'])")
        && inner.element_children().len() == 1
        && inner.immediate_text().trim().is_empty()
        && let Some(by) = inner.attr("style").and_then(|s| {
            let (x, _) = s.split_once(" scale(")?.1.split_once(',')?;
            x.parse::<f64>().ok()
        })
    {
        for (attr, start, end) in [
            ("width", "", ""),
            ("height", "", ""),
            ("style", "vertical-align:", "px"),
        ] {
            let value = svg.attr_or(attr, "");
            let size = value
                .strip_prefix(start)
                .and_then(|v| v.strip_suffix(end)?.parse::<f64>().ok());
            if let Some(size) = size {
                svg.set_attr(attr, &format!("{start}{:.2}{end}", size * by.abs()));
            }
        }
        for side in ["ltx_align_left", "ltx_align_center", "ltx_align_right"] {
            if outer.has_class(side) {
                svg.add_class(side);
            }
        }
        outer.replace_with(holder);
    }
}
