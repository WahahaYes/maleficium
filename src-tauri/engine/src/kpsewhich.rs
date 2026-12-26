//! The engine as `kpsewhich`. latexml, built without a linked libkpathsea,
//! finds every TeX file by running a `kpsewhich` executable; `convert` and
//! `dump` put a link to this binary under that name first on the child's
//! `PATH`, so a paper converts with no TeX installed. The binary also answers
//! as `maleficium-engine kpsewhich ...` for tests.
//!
//! Protocol (all latexml uses of it):
//! - `--miktex-disable-installer` anywhere: exit 1 (this is not MiKTeX).
//! - `--version`: `kpathsea version 6.3.4`.
//! - `-var-value=SELFAUTOPARENT` (or `--var-value`): the pinned TeX Live tree
//!   `/nonexistent/texlive/2022`; its last component is the year that picks
//!   latexml's format dump. Any other variable is unset: one blank line.
//! - `--expand-var ...`: two blank lines (no ls-R cache to report).
//! - `[--format=X] name...`: the first path a name resolves to, exit 0, or
//!   exit 1.
//!
//! A name, tried as given and then with `.tex` appended, resolves to a file of
//! the binding directory (`convert --binding-dir`), then of the folder of TeX
//! files (`--tex`).
//!
//! Environment (set by `session::prepare`): `MALEFICIUM_BINDINGS` and
//! `MALEFICIUM_TEX`, those two folders.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// What `--version` prints; latexml only checks that the call succeeds.
const VERSION: &str = "kpathsea version 6.3.4";
/// The TeX Live tree the folder of TeX files stands in for.
const SELF_AUTO_PARENT: &str = "/nonexistent/texlive/2022";

/// The first file `name` resolves to in the flat folders `dirs`, trying the name
/// and then the name with `.tex`. Only its last path component is looked up.
fn resolve(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let base = name.rsplit(['/', '\\']).next().filter(|b| !b.is_empty())?;
    [base, &format!("{base}.tex")]
        .into_iter()
        .flat_map(|name| dirs.iter().map(move |d| d.join(name)))
        .find(|path| path.is_file())
}

/// Whether this process was started as `kpsewhich`: a link or copy of the
/// engine with that file stem.
pub fn invoked_as_kpsewhich(argv0: Option<&OsString>) -> bool {
    argv0
        .map(Path::new)
        .and_then(Path::file_stem)
        .is_some_and(|s| s == "kpsewhich")
}

/// Answers one kpsewhich call; the exit code and stdout lines.
fn answer(args: &[String], dirs: &[PathBuf]) -> (i32, Vec<String>) {
    if args.iter().any(|a| a == "--miktex-disable-installer") {
        return (1, vec![]);
    }
    if args.iter().any(|a| a == "--version") {
        return (0, vec![VERSION.to_string()]);
    }
    let var_value = args
        .iter()
        .position(|a| a.starts_with("-var-value") || a.starts_with("--var-value"));
    if let Some(i) = var_value {
        let arg = &args[i];
        let name = match arg.split_once('=') {
            Some((_, v)) => Some(v),
            None => args.get(i + 1).map(String::as_str),
        };
        let value = if name == Some("SELFAUTOPARENT") {
            SELF_AUTO_PARENT
        } else {
            ""
        };
        return (0, vec![value.to_string()]);
    }
    if args.iter().any(|a| a == "--expand-var") {
        return (0, vec![String::new(), String::new()]);
    }
    for name in args.iter().filter(|a| !a.starts_with('-')) {
        if let Some(path) = resolve(name, dirs) {
            return (0, vec![path.to_string_lossy().into_owned()]);
        }
    }
    (1, vec![])
}

/// `kpsewhich` entry point: the arguments after the program name.
pub fn run(args: Vec<OsString>) -> i32 {
    let args: Vec<String> = args
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let dirs: Vec<PathBuf> = ["MALEFICIUM_BINDINGS", "MALEFICIUM_TEX"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect();
    let (code, lines) = answer(&args, &dirs);
    for line in lines {
        println!("{line}");
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn call(dirs: &[PathBuf], args: &[&str]) -> (i32, Vec<String>) {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        answer(&args, dirs)
    }

    #[test]
    fn probes_answer_like_kpsewhich() {
        let parent = "/nonexistent/texlive/2022";
        for (args, code, lines) in [
            (&["--version"][..], 0, &[VERSION][..]),
            (&["--miktex-disable-installer", "--version"], 1, &[]),
            (&["-var-value=SELFAUTOPARENT"], 0, &[parent]),
            (&["--var-value", "SELFAUTOPARENT"], 0, &[parent]),
            (&["-var-value=TEXMFHOME"], 0, &[""]),
            (
                &["--expand-var", "$TEXMF", "--show-path", "tex"],
                0,
                &["", ""],
            ),
        ] {
            let lines = lines.iter().map(|l| l.to_string()).collect();
            assert_eq!(call(&[], args), (code, lines), "{args:?}");
        }
    }

    #[test]
    fn names_resolve_in_the_bindings_then_the_tex_files() {
        let root = std::env::temp_dir().join(format!("kpse-test-{}", std::process::id()));
        let dirs = [root.join("bindings"), root.join("tex")];
        for (dir, names) in [
            (&dirs[0], &["hook.sty.rhai", "both.sty"][..]),
            (
                &dirs[1],
                &["both.sty", "article.cls", "twice", "twice.tex", "only.tex"],
            ),
        ] {
            fs::create_dir_all(dir).unwrap();
            for name in names {
                fs::write(dir.join(name), "").unwrap();
            }
        }
        for (args, found) in [
            (
                &["--format=tex", "hook.sty.rhai"][..],
                Some((0, "hook.sty.rhai")),
            ),
            (&["both.sty"], Some((0, "both.sty"))),
            (&["article.cls"], Some((1, "article.cls"))),
            (&["some/dir/article.cls"], Some((1, "article.cls"))),
            (&["twice"], Some((1, "twice"))),
            (&["only"], Some((1, "only.tex"))),
            (&["nope.sty", "article.cls"], Some((1, "article.cls"))),
            (&["nope.sty"], None),
            (&["dir/"], None),
        ] {
            let want = match found {
                Some((dir, name)) => (0, vec![dirs[dir].join(name).display().to_string()]),
                None => (1, vec![]),
            };
            assert_eq!(call(&dirs, args), want, "{args:?}");
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn invoked_as_kpsewhich_reads_the_file_stem() {
        for (arg, want) in [
            ("/x/bin/kpsewhich", true),
            ("kpsewhich", true),
            ("C:\\x\\kpsewhich.exe", cfg!(windows)),
            ("/x/bin/maleficium-engine", false),
        ] {
            assert_eq!(
                invoked_as_kpsewhich(Some(&OsString::from(arg))),
                want,
                "{arg}"
            );
        }
        assert!(!invoked_as_kpsewhich(None));
    }
}
