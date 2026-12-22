// maleficium-interactive.sty.rhai -- latexml-oxide runtime binding for the
// Maleficium interactive-paper package (embed-runtime/tex/
// maleficium-interactive.sty). It replaces raw loading of the .sty, which
// needs expl3 and writes PDF specials and a sidecar that mean nothing in HTML.
//
// Placeholder contract (the reader joins on it; see core/src/reflow/join.rs):
// every widget macro emits exactly one empty inline element
//
//     <span class="ltx_text m-widget m-widget-KIND"></span>
//
// with KIND folder (\interactive) or custom (\interactiveruntime, built-in
// runtimes included). `ltx:text` takes no
// arbitrary attributes, so the kind rides in a class token and the element
// itself is the mount point. The element carries no id, options or path: the
// i-th placeholder in document order joins the i-th `widget|` record of the
// <jobname>.mfw sidecar the PDF compile writes, and ids, labels, posters and
// figure numbers come from there, never from this binding.
//
// Macros of the .sty and what they become here:
//   \interactive, \interactiveruntime   placeholder, arguments read
//                       verbatim and dropped (custom: any runtime's widget)
//   \maleficiumtheme, \maleficiumsetup,
//   \maleficiumreaderstyle, \maleficiumcontents, \maleficiummeasure,
//   \maleficiumpdflink,
//   \maleficiumdescription, \maleficiumlanguage,
//   \maleficiumcanonical   no output (the PDF compile records them in the
//                       sidecar; the article never shows them)
//   \mfwSlash           no output (the PDF's brand mark)
// The package's colors are defined so \textcolor{mfwaccent} still works.
//
// Packages: the .sty loads graphicx, xcolor and keyval, and hyperref when the
// document has not; this binding does the same, so `\includegraphics` and
// `\textcolor` keep working in documents that rely on the package to load
// them. tikz, xkeyval and pgfplotstable (PDF poster drawing and error
// wording only) are not loaded: a document that draws with tikz must load
// it itself.

RequirePackage("keyval");
RequirePackage("graphicx");
RequirePackage("xcolor");
RequirePackage("hyperref", ["hidelinks"]);

RawTeX("\\definecolor{mfwaccent}{HTML}{5B2A86}\\definecolor{mfwink}{HTML}{1E1B24}\\definecolor{mfwmuted}{HTML}{6B6676}");

DefMacro("\\maleficiumtheme Semiverbatim", |x| "");
DefMacro("\\maleficiumsetup Semiverbatim", |x| "");
DefMacro("\\maleficiumreaderstyle Semiverbatim", |x| "");
DefMacro("\\maleficiumcontents Semiverbatim", |x| "");
DefMacro("\\maleficiummeasure Semiverbatim", |x| "");
DefMacro("\\maleficiumpdflink Semiverbatim", |x| "");
DefMacro("\\maleficiumdescription Semiverbatim", |x| "");
DefMacro("\\maleficiumlanguage Semiverbatim", |x| "");
DefMacro("\\maleficiumcanonical Semiverbatim", |x| "");
DefMacro("\\mfwSlash", || "");

DefConstructor("\\interactive [Semiverbatim] Semiverbatim", "<ltx:text class=\"m-widget m-widget-folder\"/>");
DefConstructor("\\interactiveruntime [Semiverbatim] Semiverbatim", "<ltx:text class=\"m-widget m-widget-custom\"/>");
