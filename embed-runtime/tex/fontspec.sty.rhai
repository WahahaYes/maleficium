// fontspec.sty.rhai -- latexml-oxide runtime binding for fontspec, in place of
// latexml's own. The page has its own fonts, so every font choice prints
// nothing. Latexml's leaves the command \newfontfamily declares undefined, so
// its name shows on the page, and takes the options only before the font.

RequirePackage("xunicode");

for name in ["fontspec", "setmainfont", "setromanfont", "setsansfont", "setmonofont", "setmathrm", "setmathsf", "setmathtt", "setboldmathrm"] {
    DefMacro("\\" + name + " []{}[]", |before, font, after| "");
}
for name in ["newfontfamily", "newfontface", "renewfontfamily", "renewfontface", "setfontfamily", "setfontface", "providefontfamily", "providefontface"] {
    let def = if name.starts_with("provide") { "\\providecommand" } else { "\\def" };
    DefMacro("\\" + name + " DefToken []{}[]", |command, before, font, after| def + command + "{}");
}
DefMacro("\\defaultfontfeatures OptionalMatch:+ []{}", |plus, fonts, features| "");
for name in ["addfontfeature", "addfontfeatures"] {
    DefMacro("\\" + name + "{}", |features| "");
}
