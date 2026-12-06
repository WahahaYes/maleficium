//! Every regex the workspace matches with, in one place: the constant
//! patterns as lazily compiled statics, and cached builders for patterns
//! that take a name. Patterns built from user input (search queries) live
//! with their callers.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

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

/// A CSS number: up to four digits each side of the point.
const CSS_NUMBER: &str = r"-?(?:\d{1,4}(?:\.\d{1,4})?|\.\d{1,4})";
/// A CSS length unit.
const CSS_UNIT: &str = r"(?:px|rem|em|ch|pt|vw|vh|%)";
/// One argument of a CSS color function: a number, maybe `%` or `deg`.
const CSS_COLOR_ARG: &str = r"(?:\d{1,3}(?:\.\d{1,4})?|\.\d{1,4})(?:%|deg)?";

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
    /// A command name with letters only, starred or not.
    STARRED_COMMAND = r"\\[A-Za-z]+\*?";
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
    /// `\and` between authors, in any case.
    AUTHOR_SEPARATOR = r"\\(?:and|And|AND)\b";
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
    /// An access to an absolute path: (1) the path.
    ABSOLUTE_PATH = r"^warning: accessing absolute path `([^`]+)`";
    /// The engine running an external tool: (1) the tool.
    EXTERNAL_TOOL = r"^note: Running external tool (\S+)";
    /// A TeX rerun: (1) the reason.
    RERUN = r"^note: Rerunning TeX because (.+?)(?: \.\.\.)?$";
    /// An output file written: (1) its base name.
    WRITING = r"^note: Writing `(?:[^`]*/)?([^`/]+)`";

    // HTML.

    /// A `<meta>` that declares a charset.
    META_CHARSET = r#"(?i)<meta[^>]*\bcharset\s*="#;
    /// A `<meta http-equiv="refresh">`.
    META_REFRESH = r#"(?i)<meta\b[^>]*?http-equiv\s*=\s*["']?\s*refresh"#;
    /// A `<head>` start tag.
    HEAD_START = r"(?i)<head(\s[^>]*)?>";
    /// An `<html>` start tag.
    HTML_START = r"(?i)<html(\s[^>]*)?>";
    /// A doctype at the start of the document.
    DOCTYPE = r"(?i)^\s*<!doctype[^>]*>";
    /// A `<script>` with an empty body: (1) its attributes.
    EMPTY_SCRIPT = r"(?is)<script\b([^>]*)>\s*</script\s*>";
    /// A `<script>` element: `attrs` and `body`.
    SCRIPT_ELEMENT = r"(?is)<script(?P<attrs>[^>]*)>(?P<body>.*?)</script\s*>";
    /// A `<style>` element: (1) its attributes, (2) its body.
    STYLE_ELEMENT = r"(?is)<style\b([^>]*)>(.*?)</style\s*>";
    /// A `<style>` element: `body`.
    STYLE_BODY = r"(?is)<style[^>]*>(?P<body>.*?)</style\s*>";
    /// A `<link>` tag: (1) its attributes.
    LINK_TAG = r"(?is)<link\b([^>]*)>";
    /// A media element's start tag: (1) the element, (2) its attributes.
    MEDIA_TAG = r"(?is)<(img|source|video|audio|track|image|embed|input)\b([^>]*)>";
    /// An `<img>` tag, quoted values may hold `>`.
    IMG_TAG = r#"(?is)<img\b(?:"[^"]*"|'[^']*'|[^>"'])*>"#;
    /// A quoted attribute: (1) the name, then the value double (2) or
    /// single (3) quoted.
    QUOTED_ATTR = r#"(?s)([a-zA-Z_:][-a-zA-Z0-9_:.]*)\s*=\s*(?:"([^"]*)"|'([^']*)')"#;
    /// An attribute that loads or links (`src href srcset poster data
    /// action`): (1) the name, then the value double (2) or single (3)
    /// quoted or bare (4).
    LOADING_ATTR = r#"(?i)[\s>](src|href|srcset|poster|data|action)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#;
    /// A `src=` attribute.
    SRC_ATTR = r"(?i)\bsrc\s*=";

    // CSS.

    /// A `url(...)` reference: the target double (1) or single (2) quoted,
    /// or bare (3), possibly empty.
    CSS_URL = r#"(?i)url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s]*))\s*\)"#;
    /// A `url(...)` reference: the target double (1) or single (2) quoted,
    /// or bare without quotes (3), not empty.
    CSS_URL_NONEMPTY = r#"(?i)url\(\s*(?:"([^"]*)"|'([^']*)'|([^)'"\s]+))\s*\)"#;
    /// An `@import`.
    CSS_IMPORT = r"(?i)@import";
    /// An `@import` of a quoted target: (1) the quoted target.
    CSS_IMPORT_QUOTED = r#"(?i)@import\s+("[^"]*"|'[^']*')"#;
    /// A CSS length: `0` or a number with a unit.
    CSS_LENGTH = &format!(r"^(?:0|{CSS_NUMBER}{CSS_UNIT})$");
    /// `min(a, b)` of two CSS lengths.
    CSS_MIN_LENGTH = &format!(r"^min\({len}, ?{len}\)$", len = format!(r"(?:0|{CSS_NUMBER}{CSS_UNIT})"));
    /// Hex digits.
    HEX_DIGITS = r"^[0-9A-Fa-f]+$";
    /// `rgb()`, `rgba()`, `hsl()` or `hsla()` with three or four arguments.
    CSS_COLOR_FUNCTION = &format!(r"^(?:rgb|rgba|hsl|hsla)\({CSS_COLOR_ARG}(?:(?:, ?| | ?/ ?){CSS_COLOR_ARG}){{2,3}}\)$");
    /// One font family: a quoted name or a bare identifier.
    FONT_FAMILY = r#"^(?:"[A-Za-z0-9][A-Za-z0-9 -]{0,39}"|[A-Za-z][A-Za-z0-9-]{0,39})$"#;
    /// A unitless number up to three digits before the point.
    UNITLESS_NUMBER = r"^(?:\d{1,3}(?:\.\d{1,4})?|\.\d{1,4})$";

    // URLs.

    /// An absolute remote URL: any scheme plus `://`, or protocol-relative.
    ABSOLUTE_URL = r"^(?:[a-zA-Z][a-zA-Z0-9+.-]*://|//)";

    // JavaScript.

    /// A quoted absolute or protocol-relative URL: (1) the URL.
    JS_QUOTED_URL = r#"['"]((?:[a-zA-Z][a-zA-Z0-9+.-]*://|//)[^'"]*)['"]"#;
    /// A module `import` of something (a binding, a list or a path).
    JS_MODULE_IMPORT = r#"(?m)\bimport\s*(?:[\w{*]|["'(])"#;
    /// A static `import ... from` or `export ... from` path: (1) and (3)
    /// the quotes, (2) the path.
    JS_FROM_PATH = r#"(?m)\b(?:import\s+(?:[^;'"]*?\bfrom\s+)?|export\s+[^;]*?\bfrom\s+)(['"])([^'"]+)(['"])"#;
    /// A dynamic `import("...")` path: (1) and (3) the quotes, (2) the path.
    JS_DYNAMIC_IMPORT_PATH = r#"\bimport\s*\(\s*(['"])([^'"]+)(['"])"#;
    /// An `eval(` call.
    JS_EVAL = r"\beval\s*\(";
    /// A `new Function(` call.
    JS_NEW_FUNCTION = r"\bnew\s+Function\s*\(";
    /// `setTimeout(` with a string first argument.
    JS_SET_TIMEOUT_STRING = r#"\bsetTimeout\s*\(\s*['"`]"#;
    /// `setInterval(` with a string first argument.
    JS_SET_INTERVAL_STRING = r#"\bsetInterval\s*\(\s*['"`]"#;
    /// An `import` at the start of a line.
    JS_IMPORT_STATEMENT = r"(?m)^\s*import\b";
    /// A dynamic `import(`.
    JS_DYNAMIC_IMPORT = r"\bimport\s*\(";
    /// An `export` at the start of a line or statement.
    JS_EXPORT_STATEMENT = r"(?m)(?:^|[;{}])\s*export\b";
    /// A `fetch(` call.
    JS_FETCH = r"\bfetch\s*\(";
    /// `XMLHttpRequest`.
    JS_XML_HTTP_REQUEST = r"\bXMLHttpRequest\b";
    /// `WebSocket`.
    JS_WEB_SOCKET = r"\bWebSocket\b";
    /// `EventSource`.
    JS_EVENT_SOURCE = r"\bEventSource\b";
    /// A `new Worker(` call.
    JS_NEW_WORKER = r"\bnew\s+Worker\s*\(";
    /// An `importScripts(` call.
    JS_IMPORT_SCRIPTS = r"\bimportScripts\s*\(";
    /// `SharedWorker`.
    JS_SHARED_WORKER = r"\bSharedWorker\b";
    /// `serviceWorker`.
    JS_SERVICE_WORKER = r"\bserviceWorker\b";
    /// `localStorage`.
    JS_LOCAL_STORAGE = r"\blocalStorage\b";
    /// `sessionStorage`.
    JS_SESSION_STORAGE = r"\bsessionStorage\b";
    /// `indexedDB`.
    JS_INDEXED_DB = r"\bindexedDB\b";
    /// `document.cookie`.
    JS_DOCUMENT_COOKIE = r"\bdocument\s*\.\s*cookie\b";
    /// `WebAssembly`.
    JS_WEB_ASSEMBLY = r"\bWebAssembly\b";
    /// A `.wasm` reference.
    JS_WASM_FILE = r"\.wasm\b";
    /// A `window.__` property.
    JS_WINDOW_DUNDER = r"window\s*\.\s*__[A-Za-z0-9_$]*";
    /// A `window["__` index.
    JS_WINDOW_DUNDER_INDEX = r#"window\s*\[\s*['"]__"#;

    // Runtime manifests.

    /// A runtime name: lowercase, 2 to 40 characters.
    RUNTIME_NAME = r"^[a-z][a-z0-9-]{1,39}$";
    /// `<name>@<major>`: (1) the name, (2) the major, 1 to 9999.
    RUNTIME_REF = r"^([a-z][a-z0-9-]{1,39})@([1-9][0-9]{0,3})$";
    /// A `major.minor.patch` version, each part up to 9999: (1), (2), (3).
    RUNTIME_VERSION = r"^([1-9][0-9]{0,3})\.(0|[1-9][0-9]{0,3})\.(0|[1-9][0-9]{0,3})$";
    /// A role: lowercase, up to 16 characters.
    RUNTIME_ROLE = r"^[a-z][a-z0-9]{0,15}$";
    /// A parameter key: lowercase, up to 24 characters.
    RUNTIME_KEY = r"^[a-z][a-z0-9]{0,23}$";
    /// A file extension: lowercase, up to 10 characters.
    RUNTIME_EXTENSION = r"^[a-z0-9]{1,10}$";
    /// A relative package path of plain segments.
    PACKAGE_PATH = r"^[A-Za-z0-9._-]+(/[A-Za-z0-9._-]+)*$";
    /// A vendored package name (npm-style, scoped or not).
    VENDORED_NAME = r"^[a-z0-9@][a-z0-9._/@-]{0,213}$";
    /// A vendored package version.
    VENDORED_VERSION = r"^[0-9A-Za-z.+-]{1,64}$";
    /// A string parameter value: up to 200 characters, none of `|,{}#\%`.
    STRING_VALUE = r"^[^|,{}#\\%]{0,200}$";
    /// An integer parameter value: up to 15 digits.
    INTEGER_VALUE = r"^-?(0|[1-9][0-9]{0,14})$";
    /// A number parameter value: an integer, fraction and exponent.
    NUMBER_VALUE = r"^-?(0|[1-9][0-9]{0,14})(\.[0-9]{1,15})?([eE][+-]?[0-9]{1,3})?$";
}

/// Compiled patterns built from one input each, by input.
type Cache = LazyLock<Mutex<HashMap<String, Regex>>>;

/// The pattern `build` makes from `input` (escaped), compiled once per input.
fn cached(
    cache: &Cache,
    input: &str,
    build: impl FnOnce(&str) -> String,
) -> Result<Regex, regex::Error> {
    let mut compiled = cache.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(re) = compiled.get(input) {
        return Ok(re.clone());
    }
    let re = Regex::new(&build(&regex::escape(input)))?;
    compiled.insert(input.to_string(), re.clone());
    Ok(re)
}

/// The start of the closing tag `</tag`, in any case: (1) the tag name.
pub fn closing_tag(tag: &str) -> Result<Regex, regex::Error> {
    static CACHE: Cache = LazyLock::new(Default::default);
    cached(&CACHE, tag, |t| format!(r"(?i)</({t})"))
}

/// The attribute `name=value` at the start or after whitespace: the value
/// double (1) or single (2) quoted, or bare (3).
pub fn attr_assignment(name: &str) -> Result<Regex, regex::Error> {
    static CACHE: Cache = LazyLock::new(Default::default);
    cached(&CACHE, name, |n| {
        format!(r#"(?is)(?:^|\s){n}\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)
    })
}

/// The attribute `name`, with its value if it has one, and the whitespace
/// before it.
pub fn attr(name: &str) -> Result<Regex, regex::Error> {
    static CACHE: Cache = LazyLock::new(Default::default);
    cached(&CACHE, name, |n| {
        format!(r#"(?is)(?:^|\s){n}(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+))?"#)
    })
}

#[cfg(test)]
mod tests;
