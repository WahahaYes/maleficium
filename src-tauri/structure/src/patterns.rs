//! Every constant regex the workspace matches with, in one place, as lazily
//! compiled statics. Patterns built from user input (search queries) live
//! with their callers.

use std::sync::LazyLock;

use regex::Regex;

/// Defines each constant pattern once, as a doc comment, a name and the
/// pattern, and lists them all in `ALL` for the test that compiles every one.
macro_rules! patterns {
    ($($(#[$attr:meta])* $name:ident = $pattern:expr;)+) => {
        $(
            $(#[$attr])*
            pub static $name: LazyLock<Regex> =
                // Constant pattern: patterns::tests compiles every one.
                LazyLock::new(|| Regex::new($pattern).unwrap());
        )+

        /// Every constant pattern, by name.
        #[cfg(test)]
        pub(crate) static ALL: &[(&str, &LazyLock<Regex>)] = &[$((stringify!($name), &$name)),+];
    };
}

patterns! {
    // LaTeX source.

    /// A sectioning command up to `\paragraph`: (1) the level, (2) the title.
    // Bodies match `[^}]*` and are length-checked after: equivalent to a
    // bounded repetition (the class cannot cross the closing brace) without
    // the automaton blow-up a Unicode `{1,200}` costs.
    SECTION = r"\\(chapter|section|subsection|subsubsection|paragraph)\*?\{([^}]*)\}";
    /// `\label{key}`: (1) the key.
    LABEL = r"\\label\{([^}]*)\}";
    /// `\begin{figure}` or `\begin{table}`, starred or not: (1) the environment.
    FLOAT_BEGIN = r"\\begin\{(figure|table)\*?\}";
    /// `\caption[short]{text}`: (1) the text.
    CAPTION = r"\\caption(?:\[[^\]]*\])?\{([^}]*)\}";
    /// `\includegraphics[opts]{path}`: (1) the path.
    INCLUDEGRAPHICS = r"\\includegraphics(?:\[[^\]]*\])?\{([^}]*)\}";
    /// `\input{path}` or `\include{path}`: (1) the path.
    INPUT_OR_INCLUDE = r"\\(?:input|include)\{([^}]*)\}";
    /// `\input`, `\include` or `\subfile`: (1) the command, (2) the path.
    INPUT_COMMAND = r"\\(input|include|subfile)\{([^}]*)\}";
    /// A text-formatting command with one argument: (1) the argument.
    TEXT_FORMAT = r"\\(?:textbf|textit|textsc|textsf|texttt|emph|verb)\{([^}]*)\}";
    /// Inline `$...$` math.
    INLINE_MATH = r"\$[^$]*\$";
    /// A command name with letters only, and one following whitespace.
    COMMAND_AND_SPACE = r"\\[a-zA-Z]+\s?";
    /// A command name with letters and `@`.
    MACRO_NAME = r"\\[A-Za-z@]+";
    /// A run of whitespace.
    WHITESPACE = r"\s+";
    /// A reference command (`\ref`, `\cref`, ...): (1) the key list.
    REF = r"\\(?:ref|eqref|pageref|autoref|nameref|vref|cref|Cref|cpageref|Cpageref)\*?\{([^}]*)\}";
    /// Any `\...cite...` command (natbib, biblatex, plain) with up to two
    /// optional arguments before the key list: (1) the key list.
    CITE = r"\\[a-zA-Z]*cite[a-zA-Z]*\*?(?:\s*\[[^\]]*\]){0,2}\s*\{([^}]*)\}";
    /// A command that names a key or a file: label, ref, cite and input
    /// forms. (1) the command, (2) the braced argument.
    KEYED_COMMAND = r"\\(label|ref|eqref|pageref|autoref|nameref|vref|cref|Cref|cpageref|Cpageref|[a-zA-Z]*cite[a-zA-Z]*|input|include|subfile)\*?(?:\s*\[[^\]]*\]){0,2}\s*\{([^}]*)\}";
    /// `\bibliography{files}`: (1) the file list.
    BIBLIOGRAPHY = r"\\bibliography\{([^}]*)\}";
    /// `\addbibresource[opts]{file}`: (1) the file.
    ADDBIBRESOURCE = r"\\addbibresource(?:\[[^\]]*\])?\{([^}]*)\}";
    /// A package or class load: (1) the command, (2) the options, (3) the names.
    PACKAGE_LOAD = r"\\(usepackage|RequirePackage|documentclass|LoadClass)\s*(?:\[([^\]]*)\])?\s*\{([^}]*)\}";
    /// A fontspec font selection: (1) the font name.
    FONT_SELECTION = r"\\(?:setmainfont|setsansfont|setmonofont|setmathfont|fontspec|(?:newfontfamily|newfontface)\s*\\[A-Za-z@]+)\s*(?:\[[^\]]*\])?\s*\{([^}]*)\}";
    /// `\write18`.
    WRITE18 = r"\\write18\b";
    /// The head of a macro definition: (1) the defining command, then the
    /// name braced (2) or bare (3). The rest (parameters, body) is read by
    /// brace matching.
    MACRO_DEFINITION = r"\\(newcommand|renewcommand|providecommand|DeclareRobustCommand|DeclareMathOperator|NewDocumentCommand|RenewDocumentCommand|ProvideDocumentCommand|DeclareDocumentCommand|def|gdef|edef|xdef)\b\*?\s*(?:\{\s*(\\[A-Za-z@]+|\\.)\s*\}|(\\[A-Za-z@]+|\\.))";
    /// A `% !TEX root = file` magic comment: (1) the file.
    TEX_ROOT_COMMENT = r"(?im)^\s*%\s*!\s*TEX\s+root\s*=\s*(.+?)\s*$";
    /// `\documentclass[opts]{class}`.
    DOCUMENTCLASS = r"\\documentclass(\[[^\]]*\])?\{[^}]*\}";

    // BibTeX.

    /// The head of a bib entry: (1) the type, (2) the key.
    BIB_ENTRY_HEAD = r"@([a-zA-Z]+)\s*[{(]\s*([^,\s{}()]+)\s*,";
    /// An author, title or year field: (1) the field, then the value
    /// braced (2), quoted (3) or a bare number (4).
    BIB_SUMMARY_FIELD = r#"(?i)\b(author|title|year)\s*=\s*(?:\{((?:[^{}]|\{[^{}]*\})*)\}|"([^"]*)"|(\d+))"#;

    // Engine logs.

    /// A `file.tex:line: message` log line: (1) the path, (2) the line,
    /// (3) the message.
    LOG_FILE_LINE = r"(?:^|\s)((?:[A-Za-z]:)?[\w\-./\\]+\.tex):(\d+):?\s*(.*)";
    /// XeTeX font tracing's request line (`\XeTeXtracingfonts=1`, set by
    /// libertine.sty under XeTeX).
    FONT_TRACE_REQUEST = r#"^Requested font ".+" at [0-9.]+pt$"#;
    /// XeTeX font tracing's resolution line.
    FONT_TRACE_TARGET = r"^-> \S+$";
    /// An undefined reference or citation, or a multiply defined label:
    /// (1) `Reference` or `Citation`, (2) its key, (3) the input line,
    /// (4) the label.
    TEX_WARNING = r"LaTeX Warning: (?:(Reference|Citation) [`']([^']+)' on page \S+ undefined on input line (\d+)|Label `([^']+)' multiply defined)";
    /// The engine starting a download: (1) the file.
    DOWNLOADING = r"^note: downloading (\S.*)$";
    /// A failed download: (1) the file.
    FETCH_FAILED = r#"failed to download "([^"]+)"; please check your network connection"#;
    /// LaTeX's missing file error: (1) the file.
    FILE_NOT_FOUND = r"LaTeX Error: File `([^']+)' not found";
    /// The engine failing to open an input file: (1) the file.
    INPUT_UNOPENED = r#"^error: failed to open input file "([^"]+)""#;
    /// TeX's miss of a font's metrics: `Font \x=cmr17 not loadable: Metric
    /// (TFM) file not found`, or XeTeX's `... file or installed font not found`,
    /// with an optional `at 17.28pt`/`scaled 1200`. (1) the bare TFM name; a
    /// quoted XeTeX font name (`"Foo Sans"`, `"[foo.otf]"`) does not match.
    TFM_MISSING = r#"Font [^\s=]+=([^\s"\[\]=]+)(?: at [0-9.]+pt| scaled -?[0-9]+)? not loadable: Metric \(TFM\) file (?:or installed font )?not found"#;
    /// XeTeX's miss of a font file fontspec names by file (the TU default's Latin
    /// Modern): `Font TU/lmr/m/it/8=[lmroman8-italic]:mapping=tex-text; at 8.0pt
    /// not loadable: ...`. (1) the bracketed name, the file (`.otf` when bare).
    OTF_MISSING = r#"Font [^\s=]+=\[([^\s"\[\]]+)\](?::\S*)?(?: at [0-9.]+pt| scaled -?[0-9]+)? not loadable: Metric \(TFM\) file or installed font not found"#;
    /// xdvipdfmx's miss of the glyph file behind a font TeX already measured:
    /// `warning: >> Please check if kpathsea library can find this font: cmmi10.pfb`.
    /// TeX succeeded, so only the PDF stage names the file: (1) the file.
    GLYPHS_MISSING = r"^warning: >> Please check if kpathsea library can find this font: (\S+)$";
    /// fontspec's missing font error: (1) the font.
    FONT_MISSING = r#"^error: .*Package fontspec Error: The font "([^"]+)" cannot be found"#;
    /// A package demanding `-shell-escape`: (1) the package.
    SHELL_ESCAPE = r"^error: .*Package (\S+) Error: You must invoke LaTeX with the -shell-escape flag";
    /// The engine running an external tool: (1) the tool.
    EXTERNAL_TOOL = r"^note: Running external tool (\S+)";
    /// A TeX rerun: (1) the reason.
    RERUN = r"^note: Rerunning TeX because (.+?)(?: \.\.\.)?$";
    /// An output file written: (1) its base name.
    WRITING = r"^note: Writing `(?:[^`]*/)?([^`/]+)`";

    // HTML.

    // A tag's attributes may hold a `>` in a quoted value.

    /// A `<script>` element: (1) its attributes, a `<style>` element: (2) its
    /// attributes, (3) its body, or a comment. An unclosed one runs to the end
    /// of the page and matches (4) for a style, (5) for a script, which does
    /// not run and has no attributes here, and (6) for a comment.
    RAW_TEXT = r#"(?is)<script((?:[\s/](?:=\s*"[^"]*"|=\s*'[^']*'|[^>])*)?)>.*?</script(?:[\s/][^>]*)?>|<style((?:[\s/](?:=\s*"[^"]*"|=\s*'[^']*'|[^>])*)?)>(.*?)(?:</style(?:[\s/][^>]*)?>|(\z))|(<script[\s/>].*)|<!--(?:-?>|.*?(?:--!?>|(\z)))"#;
    /// The start of a `</script` tag: (1) its name.
    SCRIPT_CLOSE = r"(?i)</(script)";
    /// The start of a `</style` tag: (1) its name.
    STYLE_CLOSE = r"(?i)</(style)";
    /// A `<link>` tag: (1) its attributes.
    LINK_TAG = r#"(?is)<link((?:[\s/](?:=\s*"[^"]*"|=\s*'[^']*'|[^>])*)?)>"#;
    /// A media element's start tag: (1) the element, (2) its attributes.
    MEDIA_TAG = r#"(?is)<(img|source|video|audio|track|image|embed|input)((?:[\s/](?:=\s*"[^"]*"|=\s*'[^']*'|[^>])*)?)>"#;
    /// One attribute of a tag: (1) the name, then the value, if it has one,
    /// double (2) or single (3) quoted, or bare (4).
    ATTR = r#"(?s)([^\s"'>/=]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?"#;
    /// One candidate of a `srcset`: (1) its address.
    SRCSET_URL = r"(?:^|,)[\s,]*([^\s,](?:\S*[^\s,])?)";
    /// An `<img>` tag, quoted values may hold `>`.
    IMG_TAG = r#"(?is)<img\b(?:"[^"]*"|'[^']*'|[^>"'])*>"#;
    /// A quoted attribute: (1) the name, then the value double (2) or
    /// single (3) quoted.
    QUOTED_ATTR = r#"(?s)([a-zA-Z_:][-a-zA-Z0-9_:.]*)\s*=\s*(?:"([^"]*)"|'([^']*)')"#;

    // CSS.

    /// A `url(...)` reference: the target double (1) or single (2) quoted,
    /// or bare (3), possibly empty.
    CSS_URL = r#"(?i)url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s]*))\s*\)"#;
    /// An `@import`: (1) the address.
    CSS_IMPORT = r#"(?i)@import\s*(?:url\(\s*)?["']?([^"')\s;]+)"#;

    // JavaScript.

    /// A module's `import` of a file beside it: `./`, `../` or `/`, not an
    /// address or a bare name.
    JS_FILE_IMPORT = r#"\b(?:from|import)\s*\(?\s*["']\.{0,2}/[^/]"#;

    // Runtime manifests.

    /// A runtime name: lowercase, 2 to 40 characters.
    RUNTIME_NAME = r"^[a-z][a-z0-9-]{1,39}$";
    /// `<name>@<major>`: (1) the name, (2) the major, 1 to 9999.
    RUNTIME_REF = r"^([a-z][a-z0-9-]{1,39})@([1-9][0-9]{0,3})$";
    /// A role: lowercase, up to 16 characters.
    RUNTIME_ROLE = r"^[a-z][a-z0-9]{0,15}$";
    /// A parameter key: lowercase, up to 24 characters.
    RUNTIME_KEY = r"^[a-z][a-z0-9]{0,23}$";
    /// A relative package path of plain segments.
    PACKAGE_PATH = r"^[A-Za-z0-9._-]+(/[A-Za-z0-9._-]+)*$";
    /// A string parameter value: up to 200 characters, none of `|,{}#\%`.
    STRING_VALUE = r"^[^|,{}#\\%]{0,200}$";
    /// An integer parameter value: up to 15 digits.
    INTEGER_VALUE = r"^-?(0|[1-9][0-9]{0,14})$";
    /// A number parameter value: an integer, fraction and exponent.
    NUMBER_VALUE = r"^-?(0|[1-9][0-9]{0,14})(\.[0-9]{1,15})?([eE][+-]?[0-9]{1,3})?$";
}

#[cfg(test)]
mod tests;
