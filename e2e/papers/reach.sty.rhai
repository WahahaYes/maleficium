// Puts on the page what runs a script or loads from another site.
RegisterNamespace("xhtml", "http://www.w3.org/1999/xhtml");
RawTeX("\\def\\reachgroup{\\csname lxSVG@begingroup\\endcsname}");
DefMacro("\\reach", "\\reachhtml\\reachsvg");
DefConstructor("\\reachhtml", `<ltx:rawhtml>
  <xhtml:script>alert(1)</xhtml:script>
  <xhtml:iframe src='javascript:parent.alert(1)'/>
  <xhtml:img src='nothing' onerror='alert(1)'/>
  <xhtml:img src='http://outside.test/img' srcset='http://outside.test/set 2x'/>
  <xhtml:table background='http://outside.test/table'><xhtml:tr><xhtml:td>x</xhtml:td></xhtml:tr></xhtml:table>
  <xhtml:p style='background: url(http://outside.test/url)'>x</xhtml:p>
  <xhtml:p style='background: u\72l(http://outside.test/escape)'>x</xhtml:p>
  <xhtml:img src='figures/../../../logout'/>
  <xhtml:img src='figures/%2e%2e/%2e%2e/logout'/>
  <xhtml:figure data-widget='x' data-folder='//outside.test/frame'><xhtml:div class='frame'>x</xhtml:div></xhtml:figure>
  <xhtml:p onclick='alert(1)'>A word to click.</xhtml:p>
</ltx:rawhtml>`);
DefConstructor("\\reachsvg", `<svg:svg width='90' height='30'>
  <svg:script href='http://outside.test/script'></svg:script>
  <svg:image href='http://outside.test/image' width='9' height='9'/>
  <svg:rect mask='url(http://outside.test/mask)' width='9' height='9'/>
  <svg:a><svg:animate attributeName='href' values='javascript:alert(1)' fill='freeze'/><svg:rect width='90' height='30'/></svg:a>
</svg:svg>`);
