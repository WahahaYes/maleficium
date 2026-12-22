# Interactive papers

A paper stays a normal LaTeX document that compiles to the PDF a venue wants. It can also export a self-contained web bundle where figures are live. [examples/eye-gaze-interactive/](../examples/eye-gaze-interactive/) is a worked example.

## Setup

Projects made from a template already hold `maleficium-interactive.sty`. It is an ordinary project file. For an older project, click **Add it to the project** where the log or the pre-compile warnings say it is missing, and the app puts its copy next to your main file and compiles again; or copy [the package](../embed-runtime/tex/maleficium-interactive.sty) there yourself. An agent does the same with the `scaffold` tool's `add_interactive_package` action. If a compile says the package is older than the app, delete the file and add the package again.

## Widgets

`\interactive[...]{widgets/demo/}` embeds a folder of your own HTML, run as the custom runtime `html:widgets/demo`. Every other widget is `\interactiveruntime[runtime=..., ...]{file}`, where `runtime=` names what shows the file:

| `runtime=`       | Shows                                         |
| ---------------- | --------------------------------------------- |
| `model@1`        | a glTF or GLB 3D model                        |
| `chart@1`        | a Vega-Lite chart                             |
| `table@1`        | a sortable table from CSV                     |
| `video@1`        | a local video file                            |
| `plotly@1`       | a Plotly figure saved as JSON, with hover     |
| `youtube@1`      | a YouTube video, played on a click            |
| `<name>@<major>` | a custom runtime ([RUNTIMES.md](RUNTIMES.md)) |

The main argument (`{file}`) is the runtime's primary file: the model, the chart's spec, the table's CSV, a video's thumbnail ([VIDEO-EMBEDS.md](VIDEO-EMBEDS.md)). `sources={<role>=<file>, ...}` gives files for the runtime's other roles, such as a chart's data files: `sources={data=data/a.csv, data=data/b.csv}`. The main argument already fills the primary role, so `sources=` does not name it: the same file there again is the same source, and another file is an error, which the compile's diagnostics and the widget check report as the export does. A runtime that declares no sources takes an empty main argument: `\interactiveruntime[runtime=lag-readout@1, alt={...}]{}` ([RUNTIMES.md](RUNTIMES.md#a-runtime-with-no-sources)).

Give each `alt=` text, the poster's text alternative in the exported page; a widget without it compiles with a warning and an empty alt. The package's header comments show their options by example. A built-in runtime also takes the options its runtime declares, such as `loop=true` for a video or `sort={score desc}` and `columns={name;score}` for a table. Separate the items of a list with `;`. A Plotly figure is what Python's `fig.write_json()` writes; WebGL, 3D and map traces are refused (large scatter plots fall back to SVG).

A Plotly figure takes the paper's style in both colour modes: backdrop, ink, font, palette and colour scales replace its template. That includes the template colours Plotly Express copies into each trace. What you set yourself in Python wins, such as `color_discrete_sequence=[...]` or `fig.update_layout(font_family=...)`. `template=figure` keeps the figure's own template, so it looks as it did in Python, in both modes. The playground paper (`e2e/fixtures/playground`, or `sh scripts/playground.sh`) shows both.

**Your own HTML** (`\interactive`) is a folder with an `index.html`, exported as one self-contained page: its scripts and stylesheets are inlined, and the other files it names in its markup or CSS become data URLs. Make the page self-contained in the same way. A file the page fetches at run time (`fetch`, `XMLHttpRequest`, a dynamic `import`) is not folded and will not be found: embed the data in a script instead. The export lists the folder's files it did not inline. A `type="module"` script that imports other files, and a stylesheet `@import`, are not folded either: bundle them first. The page runs with no `eval` or `new Function`, so a library that compiles code at run time will not work. Anything from another site needs its origin declared (see [Declared origins](#declared-origins)). A YouTube or Vimeo player will not play inside your page: use `youtube@1`, or a runtime that declares players ([VIDEO-EMBEDS.md](VIDEO-EMBEDS.md)). Unlike a runtime, your page gets no kit, no typed options and no sources.

## Posters

In the PDF, each widget is a still poster. Give one with `poster=`, or let Maleficium render it when you compile (models, charts, custom runtimes and your own HTML that answers the bridge). A video takes its poster from `poster=` or `at=`: `\interactiveruntime[runtime=video@1, at=2.5, alt={...}]{media/clip.mp4}` makes the frame 2.5 seconds in its poster, and the live video starts there too. A frame that renders blank is refused; H.264 MP4 renders on every platform.

A widget with no poster never stops the compile or the export. The PDF shows a placeholder in its place, and the compile warns on the widget's line with the reason: a render that failed or timed out, HTML that does not answer the bridge, or no poster renderer beside the program. A `poster=` file that does not exist warns `poster= file not found` on its widget, even when a rendered poster takes its place. A widget whose runtime waits for approval is reported as waiting, as before. An export of such a widget uses the placeholder as its poster and warns `placeholder-poster`, as does one whose `poster=` file was deleted after the compile (its poster is then cropped from the PDF).

Rendered posters are cached in `.maleficium/` beside your main file. It is safe to delete. Commit it if the paper should compile with its posters without Maleficium.

## Approving your own widgets

A custom runtime, your own HTML folder included, is code, so it runs in the app only after you approve its exact content in **View > Widgets**. Any edit asks again. While any wait, the status bar shows how many; click the count to open the panel. An agent cannot approve.

Auto-approval is a per-project setting, off by default. It approves changes to a runtime you approved before. It never approves a runtime's first run or a new origin.

### Declared origins

Your own HTML folder may declare `https` origins it frames (`framedomains=`) or loads images, scripts, styles, fonts and media from (`resourcedomains=`), in the macro or as `frameDomains` and `resourceDomains` in the folder's `widget.json`; the lists are merged. `connectDomains` is declared in `widget.json` only. A custom runtime declares the same three lists as `origins` in its `runtime.json` ([RUNTIMES.md](RUNTIMES.md)). A YouTube or Vimeo player is not one of these: it will not play inside a widget's frame ([VIDEO-EMBEDS.md](VIDEO-EMBEDS.md)).

- **It covers one runtime.** The origins go into the content security policy of that runtime's widgets; no other widget in the bundle can use them. Chromium, Firefox and WebKit enforce this.
- **Resource and connect origins work only in a folder bundle.** In a single-file bundle each widget runs inside the reader page and is held to its policy too, which allows declared frame origins and nothing else from outside. Export the folder profile, or put the files in the widget's folder.
- **The origins are part of the approval.** View > Widgets shows them, and changing them asks for approval again. Auto-approval never approves an origin the last approval did not include.
- **One approval per folder.** If two documents use the same folder with different macro origins, approving one leaves the other unapproved. Give each its own copy, or declare the origins in `widget.json`.
- **Accepted origins** are `https://`, a lowercase host name or IPv4 address, and an optional port, such as `https://media.example.org:8443`. Other schemes, wildcards, CSP keywords, paths, queries, credentials, uppercase hosts, trailing dots and bad ports are refused.
- **Policies are not egress-proof.** A content security policy limits what a page may load, not every connection the browser opens (preconnects, prerenders, blocked frames). Inside the app, on Linux, the editor window and the poster renderer turn speculative loading off; on macOS and Windows the webview offers no setting for it.

## Preview and export

**File > Preview in Browser** opens the paper in your browser. **File > Export Paper Bundle** writes it as a folder (for a web server) or one file (for email or opening from disk). Neither writes into your project.

The bundle's `index.html` is the paper reflowed for the screen, with each widget in place. A folder ships `paper.pdf` beside the page; a single file carries the PDF only when the page links it. LaTeX the converter can't read shows as raw source and is listed in the export's warnings.

`\maleficiumcontents` places the reflowed article's contents list: `left` (the default) sets it beside the text when there is room and in the text, after the abstract, otherwise; `margin` does the same but keeps the text centered and hangs the list in the margin to its left, which suits a host that centers its own content around the paper; `top` sets it in the text under the title, before the abstract; `inline` in the text after the abstract; `off` drops it. In the text the list is always open.

`\maleficiumpdflink` adds a "Download PDF" link to the page: `top` sets it under the title, before the abstract and a top contents list; `end` at the end of the article, just before the colophon; `off`, the default, shows none.

Three optional commands fill the page's head for search and sharing. `\maleficiumdescription{...}` sets its description, which is otherwise the abstract. `\maleficiumlanguage{pt-BR}` sets its language tag, `en` when absent. `\maleficiumcanonical{https://example.org/posts/paper/}` adds a canonical link, for a paper you post at one address; write `%` in it as `\%`. The PDF ignores all three. The page uses the language and url as written.

Set `SOURCE_DATE_EPOCH` (seconds since 1970) in the environment that runs Maleficium, such as a site's build, and the export is reproducible: the same sources give a byte-identical bundle, PDF included. The PDF's dates and `\today` then show that moment. Without it, each compile stamps the PDF with the time it ran.

## Hosting a bundle

An exported bundle is a static site. Upload the folder, or the one file, and let the site build add the chrome it needs. However the bundle's format version changes, these anchors stay where they are:

- The head holds exactly one `<title>`. Add your head tags right after `</title>`. The paper's own description and canonical link, when it has them, follow `</title>` too, after yours; a host that sets its own should remove `meta[name="description"]` and `link[rel="canonical"]` from the bundle.
- The page has exactly one `<main>` start tag, written `<main>` with no attributes, and one `</main>`, both children of `<body>`. Add top-of-page chrome, such as a back link or a banner, right after `<main>`, or set the page in your own layout: a masthead before `<main>`, a footer after `</main>`, a wrapper around both.
- `<main>`'s width, margins and padding are yours to set: any rule of yours on `main` wins over the reader's. The paper lays itself out in the width `<main>` has, not the window's: a paper with its contents on the `left` sets the list beside the text once `<main>` has 62rem inside its padding, and in the text, after the abstract, below that; with `margin`, from 74rem.
- The reader's rules style only what is inside `<main>` and the reader's own elements, whose classes start with `m-`. Chrome a host puts beside `<main>` inherits the body's font and colours and nothing else, apart from `box-sizing: border-box` on every element and smooth scrolling; set your own on your wrapper.
- A host with its own light and dark control sets `data-m-mode` on `<html>` to `light`, `dark` or `system` before the body loads, for example from a script after `</title>`. The reader then follows the attribute, page and widgets, whenever the host changes it, hides its own mode button and remembers nothing.
- A folder ships `paper.pdf` beside `index.html` whatever the paper asks, so a host can link it itself. A page with `\maleficiumpdflink` holds one `<a id="pdf-link">`, its download link.
- `<footer class="m-colophon">`, the "Made with Maleficium" line, is the last thing inside `<main>`, so chrome a host adds after `</main>` follows it. A host may remove it, for example from a feed.
- The bundle's `Content-Security-Policy` is the first element in `<head>`, before the charset and the title. It allows inline styles, so a host's `<style>` works. JSON-LD (`<script type="application/ld+json">`) is data the browser never runs, so the policy does not block it.

A format bump never moves those anchors, changes the mode attribute, lets the reader's rules out of `<main>` or takes `<main>`'s box back from the host. The rest of the reader's markup and classes may change between format versions.

## Styling the reader

The reader has light and dark modes. To restyle it, name a stylesheet in your source:

```latex
\maleficiumreaderstyle{reader.css}
```

```css
/* reader.css: the light mode, then what changes in dark mode */
.m-reader {
  --m-color-bg: #faf3e8;
  --m-color-accent: #7a4a1e;
}
.m-reader[data-theme='dark'] {
  --m-color-bg: #221c17;
  --m-color-accent: #d2a679;
}
```

It applies after the reader's own rules. Set the `--m-*` variables for both modes. `url()`s may name fonts and images in the project; they are inlined so the page works offline. `@import`, remote URLs and `</` are refused with a warning.

The theme tokens on those two selectors also reach every widget and the posters Maleficium renders. For example, `--m-cat-1` to `--m-cat-8` recolour each chart and Plotly figure that uses the paper's palette. Any CSS value works except a blank one or one with a backslash, `<`, `url(`, an unclosed quote or an unbalanced parenthesis or bracket, which is left out with a warning. Other rules, and tokens inside `@media`, style the page only. The PDF changes only in posters Maleficium renders.

## Limits

- Interactive papers are tested on Linux. Poster rendering on macOS and Windows is untested.
- Preview in Browser and exported bundles run every widget without asking. Approval gates code inside the app only.
- A bundle's content security policy limits what widgets load, not every connection a browser makes ([details](#declared-origins)).
- In a single-file bundle, a widget can use only its declared frame origins ([details](#declared-origins)).
