use super::*;
use crate::widgets::Paper;

const DECAY: &str = "mfw 1
docparam|scale|-2|-5|5|0.5|1|-2.0
paramcontrol|scale
liveeq|eq-decay|eq:decay|1|inline|Exponential decay with a live rate k
param|eq-decay|k|0.5|0|2|0.05|2|0.50
docref|eq-decay|scale
result|eq-decay|1|1|22.3|100*exp(-3*k)
liveeq|eq-2|||widget|
param|eq-2|x|1|0|10|1|0|1
result|eq-2|1|2|0.00|x<1 || x>2
";

#[test]
fn the_sidecar_carries_live_equations() {
    let s = Paper::parse(DECAY, None).unwrap();
    assert_eq!(s.equations.len(), 2);
    let e = &s.equations[0];
    assert_eq!((e.id.as_str(), e.mode), ("eq-decay", Mode::Inline));
    assert_eq!(e.label.as_deref(), Some("eq:decay"));
    assert_eq!(e.number.as_deref(), Some("1"));
    assert_eq!(e.params[0].shown, "0.50");
    assert_eq!((e.params[0].default, e.params[0].places), (0.5, 2));
    assert_eq!(e.results[0].formula, "100*exp(-3*k)");
    // A document param the equation uses comes in with its fields.
    assert_eq!(s.params.len(), 1);
    assert_eq!(e.params[1], s.params[0]);
    assert!(e.params[1].document && !e.params[0].document);
    assert!(s.params[0].control, "the text places its control");
    assert_eq!(
        (e.params[1].default, e.params[1].shown.as_str()),
        (-2.0, "-2.0")
    );
    let e = &s.equations[1];
    assert_eq!(
        (e.number.clone(), e.alt.clone(), e.mode),
        (None, None, Mode::Widget)
    );
    // The formula is the last field: its || stays whole.
    assert_eq!(e.results[0].formula, "x<1 || x>2");
}

#[test]
fn malformed_live_equation_records_are_refused() {
    let widget = "widget|eq-decay|model|model@1|||house|figures/mesh.png|model=models/mesh.glb|height=1pt|Alt";
    for (bad, why) in [
        ("liveeq|Eq|||inline|", "invalid equation id"),
        ("liveeq|eq-a|||popup|", "mode `popup`"),
        ("liveeq|eq-a|||inline", "expected 6"),
        (
            "param|eq-a|k|0.5|0|2|0.05|2|0.50",
            "does not follow its liveeq",
        ),
        (
            "liveeq|eq-a|||inline|\nparam|eq-a|k_1|1|0|2|1|0|1",
            "invalid param name",
        ),
        (
            "liveeq|eq-a|||inline|\nparam|eq-a|k|1e2|0|200|1|0|100",
            "not a plain decimal",
        ),
        (
            "liveeq|eq-a|||inline|\nparam|eq-a|k|3|0|2|1|0|3",
            "default in [min, max]",
        ),
        (
            "liveeq|eq-a|||inline|\nparam|eq-a|k|1|0|2|0|0|1",
            "step > 0",
        ),
        (
            "liveeq|eq-a|||inline|\nparam|eq-a|k|1|0|2|1|0|1<b>",
            "not a decimal",
        ),
        (
            "liveeq|eq-a|||inline|\nparam|eq-a|k|1|0|2|1|0|1\nresult|eq-a|2|0|1|k",
            "expected 1",
        ),
        (
            "liveeq|eq-a|||inline|\nresult|eq-a|1|0|1|1",
            "records no param",
        ),
        (
            "liveeq|eq-a|||inline|\nliveeq|eq-a|||inline|",
            "duplicate equation id",
        ),
        ("docparam|Scale|1|0|2|1|0|1", "invalid document param name"),
        ("docparam|s|1|0|2|1|0", "expected 8"),
        ("paramcontrol|s", "a control for no document param `s`"),
        ("docparam|s|3|0|2|1|0|3", "default in [min, max]"),
        (
            "docparam|s|1|0|2|1|0|1\ndocparam|s|1|0|2|1|0|1",
            "document param `s` twice",
        ),
        (
            "liveeq|eq-a|||inline|\ndocref|eq-a|s",
            "no document param `s`",
        ),
        (
            "docparam|k|1|0|2|1|0|1\nliveeq|eq-a|||inline|\nparam|eq-a|k|1|0|2|1|0|1\ndocref|eq-a|k",
            "param `k` twice",
        ),
        (
            "docparam|s|1|0|2|1|0|1\ndocref|eq-a|s",
            "does not follow its liveeq",
        ),
        (
            format!("{widget}\nbind|eq-decay|cutoff|S").as_str(),
            "not a document param name",
        ),
        (
            format!("docparam|s|1|0|2|1|0|1\n{widget}\nbind|eq-decay|Cut|s").as_str(),
            "not a plain word",
        ),
        (
            format!("docparam|s|1|0|2|1|0|1\n{widget}\nbind|eq-decay|c|s\nbind|eq-decay|c|s")
                .as_str(),
            "binds `c` twice",
        ),
        (
            "docparam|s|1|0|2|1|0|1\nbind|w-9|c|s",
            "unknown widget `w-9`",
        ),
    ] {
        let e = Paper::parse(&format!("mfw 1\n{bad}\n"), None).unwrap_err();
        assert!(e.contains(why), "{bad}: {e}");
    }
    let clash =
        format!("mfw 1\n{widget}\nliveeq|eq-decay|||inline|\nparam|eq-decay|k|1|0|2|1|0|1\n");
    assert!(
        Paper::parse(&clash, None)
            .unwrap_err()
            .contains("also a widget's")
    );
}
