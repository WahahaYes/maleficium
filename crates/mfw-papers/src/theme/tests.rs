// The records under testdata/theme/ are real: each `.mfw` is what the
// engine wrote compiling the `.tex` beside it with the package
// (`maleficium-engine compile <name>.tex`, the package copied beside it).
// Recompile them whenever the package's theme tables change.
use super::*;
use crate::widgets::Paper;

const HOUSE: &str = include_str!("../../testdata/theme/house.mfw");
const DARK_PAGE: &str = include_str!("../../testdata/theme/dark-page.mfw");
const CREAM: &str = include_str!("../../testdata/theme/cream-times.mfw");
const STY: &str = include_str!("../../../../embed-runtime/tex/maleficium-interactive.sty");

fn theme_of(sidecar: &str) -> Theme {
    Paper::parse(sidecar).unwrap().theme
}

#[test]
fn the_house_theme_is_what_the_package_records_on_a_white_page_in_the_house_fonts() {
    assert_eq!(theme_of(HOUSE), Theme::house());
}

#[test]
fn the_package_tables_are_the_house_values() {
    let hex = |s: &str| format!("#{s}");
    let pat = regex::Regex::new(
        r"(?m)^\\mfw@(tok|col|mtok)\{(--m-[a-z0-9-]+)\}\{([^}]*)\}(?:\{([^}]*)\})?",
    )
    .unwrap();
    let mut seen = 0;
    for c in pat.captures_iter(STY) {
        let t = token(&c[2]).unwrap_or_else(|| panic!("{} is not a token", &c[2]));
        let (l, d) = match &c[1] {
            "tok" => (c[3].replace("\\mfw@pct", "%"), None),
            "mtok" => (c[3].to_string(), Some(c[4].to_string())),
            _ => (hex(&c[3]), Some(hex(&c[4]))),
        };
        assert_eq!(t.light, l, "{}", t.name);
        assert_eq!(t.dark.map(str::to_string), d, "{}", t.name);
        seen += 1;
    }
    // The three document fonts and the paper are computed, not tabled.
    assert_eq!(seen, TOKENS.len() - 4);
}

#[test]
fn the_paper_is_the_page_colour_and_the_fonts_follow_the_document() {
    for (record, paper, font) in [
        (
            DARK_PAGE,
            "#1A1F33",
            "\"Latin Modern Roman\", Georgia, serif",
        ),
        (
            CREAM,
            "#FFF8E7",
            "\"TeX Gyre Termes\", \"Times New Roman\", Times, Georgia, serif",
        ),
    ] {
        let t = theme_of(record);
        assert_eq!(t.light["--m-paper"], paper);
        assert_eq!(t.light["--m-font-body"], font);
        // The page around it keeps the house colours in both modes.
        assert_eq!(t.light["--m-color-bg"], "#FBFAF7");
        assert_eq!(t.dark, Theme::house().dark);
    }
}

fn lum(hex: &str) -> f64 {
    let h = hex.trim_start_matches('#');
    let c = |i: usize| {
        let v = f64::from(u8::from_str_radix(&h[i..i + 2], 16).unwrap()) / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * c(0) + 0.7152 * c(2) + 0.0722 * c(4)
}

fn contrast(a: &str, b: &str) -> f64 {
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[test]
fn text_reads_on_its_background_in_both_modes() {
    let t = Theme::house();
    for (mode, v) in [("light", &t.light), ("dark", &t.dark)] {
        for (fg, bg) in [
            ("--m-tooltip-fg", "--m-tooltip-bg"),
            ("--m-color-text", "--m-color-bg"),
            ("--m-color-error", "--m-color-bg"),
            ("--m-color-error", "--m-color-error-bg"),
            ("--m-color-warning", "--m-color-bg"),
        ] {
            let r = contrast(&v[fg], &v[bg]);
            assert!(r >= 4.5, "{mode}: {fg} on {bg} is {r:.2}");
        }
    }
}

#[test]
fn the_css_carries_every_token_and_the_dark_overrides() {
    let css = Theme::house().css().unwrap();
    let (light, dark) = css.split_once("\n.m-reader[data-theme=\"dark\"]").unwrap();
    for t in TOKENS {
        assert!(
            light.contains(&format!("{}:{}", t.name, t.light)),
            "{}",
            t.name
        );
        if let Some(d) = t.dark {
            assert!(dark.contains(&format!("{}:{d}", t.name)), "{}", t.name);
        } else {
            assert!(!dark.contains(t.name), "{}", t.name);
        }
    }
}

const HOSTILE: &[&str] = &[
    "#fff;}body{display:none",
    "#fff}",
    "{",
    "</style>",
    "\\74 omato",
    "#fff\n.x{}",
    "1\rrem",
    "url(https://example.org/x)",
    "URL(#x)",
    "/* x",
    "x */",
    "\"Noto Sans, serif",
    "'Noto Sans, serif",
    "\"a' \"b'",
    "x(",
    "a[",
    ")",
    "(]",
    "",
    "  ",
];

#[test]
fn values_that_could_break_out_of_their_declaration_are_refused() {
    for v in HOSTILE {
        assert!(!value_ok(v), "accepted {v:?}");
    }
}

#[test]
fn any_other_value_passes() {
    for v in [
        "oklch(70% 0.1 200)",
        "\"Noto Serif 明朝\", serif",
        "\"Noto Sans\", system-ui",
        "\"Rock 'n' Roll\", serif",
        "\"a(b\", serif",
        "clamp(1rem, calc(2vw + [x]), 2rem)",
    ] {
        assert!(value_ok(v), "{v}");
    }
}

fn record_with(line: &str) -> String {
    format!("{HOUSE}{line}\n")
}

#[test]
fn malformed_theme_lines_are_errors_naming_the_line() {
    let cases = [
        ("theme|light|--m-color-bg", "fields"),
        ("theme|light|--m-color-bg|#fff|x", "fields"),
        ("theme|sepia|--m-color-bg|#fff", "unknown theme mode"),
        ("theme|light|--m-colour-bg|#fff", "unknown theme token"),
        ("theme|light|color|red", "unknown theme token"),
        ("theme|dark|--m-font-body|serif", "has no dark value"),
        ("theme|light|--m-color-bg|#fff", "given twice"),
        ("theme|dark|--m-color-bg|#000", "given twice"),
    ];
    for (line, want) in cases {
        let e = Paper::parse(&record_with(line)).unwrap_err();
        assert!(e.contains(want) && e.contains("line"), "{line}: {e}");
    }
    for v in HOSTILE {
        let text = HOUSE.replace(
            "theme|light|--m-color-bg|#FBFAF7",
            &format!("theme|light|--m-color-bg|{v}"),
        );
        if text.lines().count() != HOUSE.lines().count() {
            // A newline in the value splits the line: still refused.
            assert!(Paper::parse(&text).is_err(), "{v:?}");
            continue;
        }
        let e = Paper::parse(&text).unwrap_err();
        assert!(
            e.contains("--m-color-bg") || e.contains("fields"),
            "{v:?}: {e}"
        );
    }
    let e = Paper::parse(&HOUSE.replace("theme|dark|--m-color-text|#DFE1E6\n", "")).unwrap_err();
    assert!(e.contains("lacks --m-color-text"), "{e}");
    assert_eq!(Paper::parse("mfw 2\n").unwrap().theme, Theme::house());
}
