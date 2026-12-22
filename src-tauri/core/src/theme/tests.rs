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
    Paper::parse(sidecar, None).unwrap().theme
}

#[test]
fn the_house_theme_is_what_the_package_records_on_a_white_page_in_the_house_fonts() {
    assert_eq!(theme_of(HOUSE), Theme::house());
}

#[test]
fn the_package_tables_are_the_house_values() {
    let hex = |s: &str| format!("#{s}");
    let pat = regex::Regex::new(
        r"(?m)^\\mfw@(tok|col|mtok|fig)\{(--m-[a-z0-9-]+)\}\{([^}]*)\}(?:\{([^}]*)\})?",
    )
    .unwrap();
    let mut seen = 0;
    for c in pat.captures_iter(STY) {
        let t = token(&c[2]).unwrap_or_else(|| panic!("{} is not a token", &c[2]));
        let (l, d) = match &c[1] {
            "tok" => (c[3].replace("\\mfw@pct", "%"), None),
            "mtok" => (c[3].to_string(), Some(c[4].to_string())),
            // A figure token's house light value is its light-plate value,
            // its dark one the dark-plate value (the house dark plate is dark).
            _ => (hex(&c[3]), Some(hex(&c[4]))),
        };
        assert_eq!(t.light, l, "{}", t.name);
        assert_eq!(t.dark.map(str::to_string), d, "{}", t.name);
        seen += 1;
    }
    // The fonts and the plate itself (bg, surface) are computed, not tabled.
    assert_eq!(seen, TOKENS.len() - 5);
}

#[test]
fn a_dark_page_is_the_plate_in_both_modes_with_light_ink_on_it() {
    let t = theme_of(DARK_PAGE);
    for m in [Mode::Light, Mode::Dark] {
        assert_eq!(t.tokens(m)["--m-figure-bg"], "#1A1F33");
        assert_eq!(t.tokens(m)["--m-figure-ink"], "#DFE1E6");
    }
    assert_eq!(
        t.tokens(Mode::Light)["--m-font-body"],
        "\"Latin Modern Roman\", Georgia, serif"
    );
    // The chrome keeps the house light page.
    assert_eq!(t.tokens(Mode::Light)["--m-color-bg"], "#FBFAF7");
}

#[test]
fn a_light_page_colour_is_the_light_plate_and_the_fonts_follow_the_document() {
    let t = theme_of(CREAM);
    assert_eq!(t.tokens(Mode::Light)["--m-figure-bg"], "#FFF8E7");
    assert_eq!(t.tokens(Mode::Light)["--m-figure-ink"], "#1E1B24");
    assert_eq!(t.tokens(Mode::Dark)["--m-figure-bg"], "#1C1F25");
    assert!(t.tokens(Mode::Light)["--m-font-body"].starts_with("\"TeX Gyre Termes\""));
    assert!(t.css().unwrap().contains("--m-paper:#FFF8E7}"));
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
fn text_on_the_plate_and_the_chrome_reads_in_every_record_and_mode() {
    for (name, t) in [
        ("house", Theme::house()),
        ("dark page", theme_of(DARK_PAGE)),
        ("cream", theme_of(CREAM)),
    ] {
        for m in [Mode::Light, Mode::Dark] {
            let v = t.tokens(m);
            let pairs = [
                ("--m-figure-ink", "--m-figure-bg", 4.5),
                ("--m-figure-ink", "--m-figure-surface", 4.5),
                ("--m-figure-accent", "--m-figure-bg", 3.0),
                ("--m-tooltip-fg", "--m-tooltip-bg", 4.5),
                ("--m-color-text", "--m-color-bg", 4.5),
                ("--m-color-error", "--m-color-bg", 4.5),
                ("--m-color-error", "--m-color-error-bg", 4.5),
                ("--m-color-warning", "--m-color-bg", 4.5),
            ];
            for (fg, bg, min) in pairs {
                let r = contrast(&v[fg], &v[bg]);
                assert!(r >= min, "{name} {m:?}: {fg} on {bg} is {r:.2}");
            }
        }
    }
}

#[test]
fn the_css_carries_every_token_and_the_dark_overrides() {
    let css = Theme::house().css().unwrap();
    let (light, dark) = css.split_once("\n.m-reader[data-theme=\"dark\"]").unwrap();
    for t in TOKENS {
        assert!(
            light.contains(&format!("{}:{};", t.name, t.light)),
            "{}",
            t.name
        );
        if let Some(d) = t.dark {
            assert!(dark.contains(&format!("{}:{d}", t.name)), "{}", t.name);
        } else {
            assert!(!dark.contains(t.name), "{}", t.name);
        }
    }
    assert!(light.contains("--m-paper:#FFFFFF}"));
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
        let e = Paper::parse(&record_with(line), None).unwrap_err();
        assert!(e.contains(want) && e.contains("line"), "{line}: {e}");
    }
    for v in HOSTILE {
        let text = HOUSE.replace(
            "theme|light|--m-color-bg|#FBFAF7",
            &format!("theme|light|--m-color-bg|{v}"),
        );
        if text.lines().count() != HOUSE.lines().count() {
            // A newline in the value splits the line: still refused.
            assert!(Paper::parse(&text, None).is_err(), "{v:?}");
            continue;
        }
        let e = Paper::parse(&text, None).unwrap_err();
        assert!(
            e.contains("--m-color-bg") || e.contains("fields"),
            "{v:?}: {e}"
        );
    }
    let e = Paper::parse(
        &HOUSE.replace("theme|dark|--m-figure-ink|#DFE1E6\n", ""),
        None,
    )
    .unwrap_err();
    assert!(e.contains("lacks --m-figure-ink"), "{e}");
    assert_eq!(Paper::parse("mfw 2\n", None).unwrap().theme, Theme::house());
}

#[test]
fn a_widget_plate_is_its_backdrop_in_both_modes_with_ink_that_reads_on_it() {
    let house = Theme::house();
    let light = house.with_plate("#faf3e8").unwrap();
    for mode in [Mode::Light, Mode::Dark] {
        let t = light.tokens(mode);
        assert_eq!(t["--m-figure-bg"], "#FAF3E8");
        assert_eq!(
            t["--m-figure-ink"],
            house.tokens(Mode::Light)["--m-figure-ink"]
        );
    }
    assert_eq!(light.tokens(Mode::Light)["--m-figure-surface"], "#EBE4DA");
    let dark = house.with_plate("#101820").unwrap();
    assert_eq!(
        dark.tokens(Mode::Light)["--m-figure-ink"],
        house.tokens(Mode::Dark)["--m-figure-ink"]
    );
    assert_eq!(dark.tokens(Mode::Dark)["--m-figure-bg"], "#101820");
    assert!(dark.css().is_ok(), "every value still passes the checks");
    for bad in ["faf3e8", "#fff", "#gggggg", "red"] {
        assert!(house.with_plate(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_reader_stylesheet_restyles_as_the_page_cascade_does() {
    let s = crate::reader_style::tokens(
        ".m-reader[data-theme=dark]{--m-cat-1:#222222;--m-radius:2px}\n\
         .m-reader{--m-cat-1:#111111;--m-cat-2:#333333;--m-radius:4px}",
    );
    let t = Theme::house().restyled(&s);
    let (l, d) = (t.tokens(Mode::Light), t.tokens(Mode::Dark));
    assert_eq!(
        (l["--m-cat-1"].as_str(), d["--m-cat-1"].as_str()),
        ("#111111", "#222222")
    );
    // A light value of a moded token leaves dark mode the theme's, as the
    // theme's dark rule outranks the author's .m-reader on the page.
    assert_eq!(l["--m-cat-2"], "#333333");
    assert_eq!(
        d["--m-cat-2"],
        Theme::house().tokens(Mode::Dark)["--m-cat-2"]
    );
    // A shared token follows into dark mode unless the dark rule sets it.
    assert_eq!(
        (l["--m-radius"].as_str(), d["--m-radius"].as_str()),
        ("4px", "2px")
    );
    assert!(t.css().is_ok());
}
