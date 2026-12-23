//! LaTeX documents and projects as data. For one text: its outline, symbols
//! (labels, refs, cites, inputs, bibliographies, packages, fonts), bib keys,
//! engine-log diagnostics, pre-compile dependency checks, and the engine
//! console's fetch, phase and missing-dependency signals. For a project: the
//! index of every file's text and symbols, with search, replace,
//! go-to-definition and the input graph over it.
//!
//! The one implementation behind every surface: the desktop app calls it
//! over a Tauri command, the MCP tools call it through `core::structure`,
//! and a web client compiles it to wasm32. Pure by contract: text in,
//! records out. No fs, no process, no Tauri: reading a project's files
//! lives with the caller.

mod checks;
pub mod definition;
mod diagnostics;
mod engine;
mod files;
pub mod graph;
mod index;
mod outline;
pub mod patterns;
pub mod replace;
pub mod search;
mod symbols;
mod text;

pub use checks::{CheckEnv, CheckKind, Finding, precompile_checks};
pub use diagnostics::{
    Diagnostic, Severity, TexWarning, TexWarningKind, diagnostics, tex_warnings,
};
pub use engine::{
    CompileLine, CompilePhase, CompileStream, FetchOutcome, LineSignal, MissingDependency,
    MissingReason, line_signal, missing_dependency, offline_reading,
};
pub use files::{TEXT_EXTENSIONS, ext_of, is_text_path};
pub use index::{
    Disk, FileView, Loc, MacroDef, Maps, ProjectIndex, ProjectMacro, Source, Unindexed,
};
pub use outline::{MAX_OUTLINE_ENTRIES, Outline, OutlineEntry, OutlineKind, outline};
pub use symbols::{InputAt, KeyAt, MACRO_BODY_MAX, MacroAt, PackageAt, Symbols, bib_keys, symbols};

/// The generated TypeScript modules for the types the frontend receives, by
/// file name in `src/lib/generated/`.
pub fn typescript() -> [(&'static str, String); 2] {
    use ts_rs::{Config, TS};
    let cfg = Config::new().with_large_int("number");
    let mut structure = module(&[
        OutlineKind::decl(&cfg),
        OutlineEntry::decl(&cfg),
        Severity::decl(&cfg),
        Diagnostic::decl(&cfg),
        FetchOutcome::decl(&cfg),
        MissingReason::decl(&cfg),
        MissingDependency::decl(&cfg),
        CompilePhase::decl(&cfg),
        LineSignal::decl(&cfg),
        CompileStream::decl(&cfg),
        CompileLine::decl(&cfg),
        CheckKind::decl(&cfg),
        Finding::decl(&cfg),
    ]);
    structure.push_str("\n/** Extensions (lowercase, with the dot) of files that open as text. */\nexport const TEXT_EXTENSIONS: readonly string[] = [\n");
    for e in TEXT_EXTENSIONS {
        structure.push_str(&format!("  '{}',\n", e));
    }
    structure.push_str("];\n");
    [
        ("structure.ts", structure),
        ("index.ts", module(&index::declarations(&cfg))),
    ]
}

/// A generated module that exports `decls`.
fn module(decls: &[String]) -> String {
    let mut out = String::from(
        "// Generated from crates/mfw-structure. Do not edit:\n\
         // change the Rust types, then run\n\
         //   MALEFICIUM_WRITE_TS=1 cargo test\n",
    );
    for d in decls {
        out.push_str("\nexport ");
        out.push_str(d);
        out.push('\n');
    }
    out
}

/// Content revision: FNV-1a 64 over `(name, text)` pairs in order, as 16 hex
/// chars. Stable across builds and platforms (unlike `DefaultHasher`).
pub fn revision<'a>(parts: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut h = OFFSET;
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(PRIME);
        }
    };
    for (name, text) in parts {
        feed(name.as_bytes());
        feed(&[0]);
        feed(text.as_bytes());
        feed(&[0]);
    }
    format!("{:016x}", h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(clippy::disallowed_methods, reason = "reads the generated files")]
    fn typescript_bindings_are_fresh() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/lib/generated");
        for (name, want) in typescript() {
            let path = dir.join(name);
            if std::env::var_os("MALEFICIUM_WRITE_TS").is_some() {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(&path, &want).unwrap();
            }
            let have = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(
                have == want,
                "{} is stale: run MALEFICIUM_WRITE_TS=1 cargo test",
                path.display()
            );
        }
    }

    #[test]
    fn revision_is_stable_and_content_sensitive() {
        let a = revision([("main.tex", "x")]);
        assert_eq!(a, revision([("main.tex", "x")]));
        assert_eq!(a.len(), 16);
        assert_ne!(a, revision([("main.tex", "y")]));
        assert_ne!(a, revision([("other.tex", "x")]));
        // The separator keeps name/text boundaries from colliding.
        assert_ne!(revision([("ab", "c")]), revision([("a", "bc")]));
    }
}
