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

The main argument (`{file}`) is the runtime's primary file: the model, the chart's spec, the table's CSV, a video's thumbnail ([VIDEO-EMBEDS.md](VIDEO-EMBEDS.md)). `sources={<role>=<file>, ...}` gives files for the runtime's other roles, such as a chart's data files: `sources={data=data/a.csv, data=data/b.csv}`. The main argument already fills the primary role, so `sources=` does not name it: the same file there again is the same source, and another file is an error, which the compile's diagnostics report as the export does. A runtime that declares no sources takes an empty main argument: `\interactiveruntime[runtime=lag-readout@1, alt={...}]{}` ([RUNTIMES.md](RUNTIMES.md#a-runtime-with-no-sources)).

Give each `alt=` text, its text alternative in the exported page; a widget without it compiles with a warning and an empty alt. The package's header comments show their options by example. A built-in runtime also takes the options its runtime declares, such as `loop=true` for a video or `sort={score desc}` and `columns={name;score}` for a table. Separate the items of a list with `;`. A Plotly figure is what Python's `fig.write_json()` writes; WebGL, 3D and map traces are refused (large scatter plots fall back to SVG).

A Plotly figure takes the paper's style in both colour modes: backdrop, ink, font, palette and colour scales replace its template. That includes the template colours Plotly Express copies into each trace. What you set yourself in Python wins, such as `color_discrete_sequence=[...]` or `fig.update_layout(font_family=...)`. `template=figure` keeps the figure's own template, so it looks as it did in Python, in both modes. The playground paper (`e2e/fixtures/playground`, or `sh scripts/playground.sh`) shows both.

**Your own HTML** (`\interactive`) is a folder with an `index.html`, exported as one self-contained page: its scripts and stylesheets are inlined, and the other files it names in its markup or CSS become data URLs. Make the page self-contained in the same way. A file the page fetches at run time (`fetch`, `XMLHttpRequest`, a dynamic `import`) is not folded and will not be found: embed the data in a script instead. The export lists the folder's files it did not inline. A `type="module"` script that imports other files, and a stylesheet `@import`, are not folded either: bundle them first. What the page loads from other sites works in the exported page and not in the app's Article tab ([What a widget may load](#what-a-widget-may-load)). A YouTube or Vimeo player will not play inside your page: use `youtube@1`, or a runtime that declares players ([VIDEO-EMBEDS.md](VIDEO-EMBEDS.md)). Unlike a runtime, your page gets no kit, no typed options and no sources.

## Posters

The PDF shows a still picture of each widget, its poster. `poster=` names it: a PDF, PNG or JPEG file of the project, drawn at the widget's size. The exported page shows the same picture until the widget runs, with scripts off, and in print. A table is the exception in the PDF, which prints its first rows (`pdfrows=`); its `poster=` is for the page.

The path starts from the main file's folder, and `\graphicspath` does not apply to it. It may climb with `../` but not out of the project, where the exported page shows a placeholder instead. The file ends in `.pdf`, `.png`, `.jpg` or `.jpeg`, all lower or all upper case.

A widget with no `poster=`, or one whose file is missing or in another format, shows a box labelled "Interactive figure" in the PDF and on the page. The compile and the export each warn once about it, the compile on the widget's line of the source, and neither stops.

## What a widget may load

A widget is code, and it runs without asking, in the app and in the exported page. Its frame has no origin of its own, so it cannot act as the site around it or read that site's storage and logins.

**In the exported page** a widget may load anything from any site, and its links, downloads, forms and dialogs work. The exception is a runtime on the widget kit in a folder export, a built-in or [your own](RUNTIMES.md#runtimejson): it runs under the page's own policy, with no `eval`, and it loads nothing from other sites except an `https` page in a frame. Other sites see requests from the origin `null`, so a `fetch` works only where the server allows every origin. An exported paper can break when a site it loads from goes away: keep libraries and data in the widget's folder.

**In the app's Article tab** a widget has no network, because the tab runs the widgets of any project you open. Requests to other sites, links, downloads and forms are blocked there ([Limits](#limits)). Check a widget that needs them with **File > Preview in Browser**.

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
- A folder's `assets/` holds the widgets' source files, each as `<sha256>.bin`. Serve them as `application/octet-stream`, which is what hosts give a `.bin` file: a web page among them, served as one, would run as your site. A host may not compress them unless you ask it to.
- `<footer class="m-colophon">`, the "Made with Maleficium" line, is the last thing inside `<main>`, so chrome a host adds after `</main>` follows it. A host may remove it, for example from a feed.
- A folder's `Content-Security-Policy` is the first element in `<head>`, before the charset and the title; a single file has none. It allows inline styles, so a host's `<style>` works. JSON-LD (`<script type="application/ld+json">`) is data the browser never runs, so the policy does not block it.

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

The theme tokens on those two selectors also reach every widget. For example, `--m-cat-1` to `--m-cat-8` recolour each chart and Plotly figure that uses the paper's palette. Any CSS value works except a blank one or one with a backslash, `<`, `url(`, an unclosed quote or an unbalanced parenthesis or bracket, which is left out with a warning. Other rules, and tokens inside `@media`, style the page only. The PDF does not change.

## Limits

- Interactive papers are tested on Linux.
- Preview in Browser runs a paper's widgets with the network, whoever wrote them.
- The Article tab's block is tested on Linux only. It has three parts: the page's policy, a proxy address that nothing serves, which takes what the policy does not cover, and the removal of WebRTC, which uses no proxy. macOS and Windows have the same three. On Windows the webview uses no proxy for your own computer (`localhost`) or link-local addresses. A widget there can still open an empty connection to one of their ports; the policy stops any request.
