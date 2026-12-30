// maleficium-interactive.sty.rhai -- latexml-oxide runtime binding for the
// Maleficium interactive-paper package (embed-runtime/tex/
// maleficium-interactive.sty). It replaces raw loading of the .sty, which
// needs expl3 and writes PDF specials and a sidecar that mean nothing in HTML.
//
// Placeholder contract (the reader joins on it; see crates/mfw-papers/src/reflow/article.rs):
// \interactive emits exactly one empty inline element
//
//     <span class="ltx_text m-widget"></span>
//
// which is the mount point. The element carries no id, options or path: the
// i-th placeholder in document order joins the i-th `widget|` record of the
// <jobname>.mfw sidecar the PDF compile writes, and ids, labels, posters and
// figure numbers come from there, never from this binding.
//
// Macros of the .sty and what they become here:
//   \interactive        placeholder, arguments dropped
//   \maleficiumpage     no output (the PDF compile records it in the sidecar;
//                       the article never shows it)
//   \mfwSlash           no output (the PDF's brand mark)
// The package's colors are defined so \textcolor{mfwaccent} still works.
//
// Packages: the .sty loads graphicx and xcolor, and hyperref when the document
// has not; this binding does the same, so `\includegraphics` and
// `\textcolor` keep working in documents that rely on the package to load
// them. tikz (PDF poster drawing only) is not loaded: a document that
// draws with it must load it itself.

RequirePackage("graphicx");
RequirePackage("xcolor");
RequirePackage("hyperref", ["hidelinks"]);

RawTeX("\\definecolor{mfwaccent}{HTML}{5B2A86}\\definecolor{mfwink}{HTML}{1E1B24}\\definecolor{mfwmuted}{HTML}{6B6676}");

DefMacro("\\maleficiumpage Semiverbatim", |x| "");
DefMacro("\\mfwSlash", || "");

DefMacro("\\interactive [] Semiverbatim", |options, folder| "\\mfw@widget");
DefConstructor("\\mfw@widget", "<ltx:text class=\"m-widget\"/>");
