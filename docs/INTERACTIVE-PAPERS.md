# Interactive papers

A paper stays a normal LaTeX document that compiles to the PDF a venue wants. It can also export a self-contained web bundle where figures are live. [examples/eye-gaze-interactive/](../examples/eye-gaze-interactive/) is a worked example: a published paper whose four figures are [folder widgets](#a-folder-widget), two of them one folder with different options.

## Setup

Projects made from a template already hold `maleficium-interactive.sty`. It is an ordinary project file. For an older project, click **Add it to the project** where the log or the pre-compile warnings say it is missing, and the app puts its copy next to your main file and compiles again; or copy [the package](../embed-runtime/tex/maleficium-interactive.sty) there yourself. An agent does the same with the `scaffold` tool's `add_interactive_package` action. If a compile says the package is older than the app, delete the file and add the package again.

## Widgets

`\interactive[...]{widgets/demo/}` shows a web page of your own, a folder with an `index.html` ([A folder widget](#a-folder-widget)). Every other widget is `\interactiveruntime[runtime=..., ...]{file}`, where `runtime=` names what shows the file:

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

A Plotly figure takes the paper's style in both colour modes: backdrop, ink, font, palette and colour scales replace its template. That includes the template colours Plotly Express copies into each trace. What you set yourself in Python wins, such as `color_discrete_sequence=[...]` or `fig.update_layout(font_family=...)`. `template=figure` keeps the figure's own template, so it looks as it did in Python, in both modes.

## A folder widget

`\interactive` shows a folder of the project that holds an `index.html`. The folder is an ordinary web page: it needs nothing from Maleficium, and you can work on it in a browser from any local web server. This one draws a bar for each row of a CSV file:

```latex
\interactive[poster=figures/scores.png, width=\linewidth, height=6cm, id=fig-scores,
  alt={Scores of our model by epoch}, options={model=ours, title={Ours, by epoch}}]{widgets/scores/}
```

```html
<!-- widgets/scores/index.html -->
<!doctype html>
<title>Scores</title>
<link rel="stylesheet" href="style.css" />
<link rel="data" id="scores" href="scores.csv" />
<h1></h1>
<canvas></canvas>
<script src="app.js"></script>
```

```css
/* widgets/scores/style.css */
body {
  margin: 1rem;
  color: var(--m-color-text, #222);
  font: var(--m-size-base, 1rem) var(--m-font-body, serif);
}
h1 {
  margin: 0;
  font: inherit;
}
canvas {
  width: 100%;
  height: 12rem;
}
```

```js
// widgets/scores/app.js
const options = new URLSearchParams(location.hash.slice(1));
const canvas = document.querySelector('canvas');
let scores = [];

function draw() {
  const root = getComputedStyle(document.documentElement);
  const width = (canvas.width = canvas.clientWidth);
  const height = (canvas.height = canvas.clientHeight);
  const pen = canvas.getContext('2d');
  pen.fillStyle = root.getPropertyValue('--m-color-accent') || '#5b2a86';
  scores.forEach((score, i) => {
    const bar = (score / 100) * height;
    pen.fillRect((i * width) / scores.length, height - bar, width / scores.length - 8, bar);
  });
}

document.querySelector('h1').textContent = options.get('title') ?? 'Scores';
fetch(document.getElementById('scores').href)
  .then((file) => file.text())
  .then((text) => {
    const [names, ...rows] = text
      .trim()
      .split('\n')
      .map((line) => line.split(','));
    const column = names.indexOf(options.get('model') ?? 'ours');
    scores = rows.map((row) => Number(row[column]));
    draw();
  });
addEventListener('resize', draw);
addEventListener('message', (event) => {
  if (event.data?.type === 'theme') draw();
});
```

```csv
epoch,ours,baseline
1,52,48
2,61,55
3,70,58
```

**Keys.** `\interactive` takes `poster`, `width`, `height`, `id`, `alt` and `options`. An `id` is made of lower-case letters, digits and hyphens, and starts and ends with a letter or a digit. `alt` and `poster` hold no `|`. Another key, or a value that breaks these rules, stops the compile. A folder the widget cannot use is an error on its line, which stops the export but not the PDF ([What is refused](#what-is-refused)).

**Options** are for the page alone, and arrive as text in its address: `new URLSearchParams(location.hash.slice(1)).get('model')`. Write `\#`, `\%`, `\&`, `\_`, `\$`, `\{` and `\}` for those characters, and put a value that holds a comma in braces. Each option has a value (`x=` for an empty one) and is given once. An accent or a symbol, such as `\'e`, `\textdegree` or `\ldots`, arrives as its character. Any other command goes and leaves the text it holds: `\textbf{ours}` arrives as `ours`. A length is text too, so `\hspace{1cm}` leaves `1cm`. Any number of figures may show one folder with different options, and an export holds the folder's page once.

**Files.** An export makes the page one self-contained document. It carries the files the page names by a relative path: `src` on scripts, images, video and audio, `poster` on a video, `href` on a `<link>`, and `url()` in a stylesheet or a `<style>`. A path may leave the folder with `../` but not the project. The page and its files come to at most 64 MiB, a file counted each time the page names it; a larger page stops the export. An address on another site stays as written ([What a widget may load](#what-a-widget-may-load)).

- **Data:** name the file with `<link rel="data" id="scores" href="scores.csv">` and `fetch` that element's `href`, as above. A file that only a script names is not carried.
- **Links and frames:** a file of the project in an `<a href>` or an `<iframe src>` is not carried either. Name it with a `<link rel="data">` too. A script then gives the link's `href` to the `<a>`, or `fetch`es it and puts the text in the frame's `srcdoc`. The files a framed page names are not carried.
- **Downloads:** such an `<a>` with a `download` attribute saves the file in a single-file export. In a folder export it does so only in Chromium browsers: Firefox and Safari block a download of any `data:` or `blob:` address there. Link to the file on the web with `target="_blank"` instead.
- **Hidden files:** a file is hidden when its name, or the name of a folder on its path, starts with a dot, as in `.env` and `.git/config`. A link to a hidden file counts as one too. The page never carries one, because hidden files often hold keys and tokens and an exported page is public. To use such a file, give it another name, and only if it may be published.
- **Image sizes:** a `srcset` that names files is not carried. The export drops it with a warning, and the image's `src` shows.
- **Modules:** bundle a `type="module"` script that imports other files, and a stylesheet that uses `@import`, into one file first.
- **Unclosed tags:** the export reads a `<script>`, a `<style>` or a `<!--` that is not closed to the end of the page, and carries no file named after it. Write `&lt;` for a `<` that is text.
- **Warnings:** the export lists each path that names no file or a hidden one, each file of the folder that it did not carry, apart from the README, licences and hidden files, and each thing above that it left out.

**Colours and fonts.** The page's root element gets the reader's colour mode, as `data-theme="light"` or `"dark"` and as `color-scheme`, and these custom properties:

- `--m-color-bg`, `--m-color-surface`, `--m-color-text`, `--m-color-muted`, `--m-color-rule`, `--m-color-link`, `--m-color-accent`, `--m-color-target`, `--m-color-error`, `--m-color-error-bg`, `--m-color-warning`
- `--m-font-body`, `--m-font-heading`, `--m-font-mono`, `--m-font-math`, `--m-size-base`, `--m-radius`

They change when a reader changes the mode, so CSS that uses them follows on its own. Give each a fallback, as in `var(--m-color-text, #222)`, for the page opened outside a paper. A script that draws with a colour listens for the message of type `theme` and draws again: the root holds the new values by then. The font names are the paper's, and the font files are not in your page. Name your own with `@font-face`.

**Size.** The figure sets the widget's width and the page's content sets its height, from 120 pixels up to 960 or twice the window's height, whichever is larger. A canvas or a map needs a height of its own. One that fills its frame (`height: 100vh`) keeps the poster's shape. The reader sees the poster until the page and what it names have loaded.

**Another site's page, such as a video player.** A widget's frame has no origin, and some sites do not run in it, YouTube and Vimeo among them. The widget can ask the reader to show such a page over it instead:

```js
function ask(message) {
  parent.postMessage({ mfw: 1, ...message }, '*');
}
const player = document.getElementById('player');
player.addEventListener('click', () => {
  const box = player.getBoundingClientRect();
  ask({
    type: 'embed-open',
    url: 'https://www.youtube-nocookie.com/embed/ANOevQ_9mPg?autoplay=1',
    rect: [box.x, box.y, box.width, box.height],
  });
});
addEventListener('message', (event) => {
  if (event.data?.type === 'embed') console.log(event.data.state); // open, closed or refused
});
```

- `embed-move` with a new `rect` places the page again, and `embed-close` removes it. A widget has one such page at a time.
- The address starts with `https://` and is on another site than the paper.
- **A page of the paper's own site is refused**, whatever its port. The reader is part of that site, so the site's own protection against framing would let the page in, and a widget could show part of a page that the person reading is signed in to. A page elsewhere that leads back to the paper's address is closed when it arrives, and the widget hears `refused`.
- To show a page of the paper's own site, link to it with `target="_blank"`, or put an `<iframe>` in the widget. In the `<iframe>` the page has no origin, and it stays out if the site forbids framing. The browser may still send the reader's cookies with it.
- A preview opened from disk cannot know the paper's site. A page of that site opens in the preview and is refused once the paper is published.
- The app's Article tab refuses every page, and a line under the figure names its site. Everywhere else the browser's console gives the reason for a refusal.
- The widget hears `open` when the reader adds the frame, before the page loads. A site that forbids framing gives `open` too, and the browser shows an empty box or an error there.
- The `rect` is in the widget's own pixels. The page covers what your widget draws there, and is cut off at the widget's edges.
- Open it on a click, as here, so that nothing loads from the other site before a reader asks.

## Posters

The PDF shows a still picture of each widget, its poster. `poster=` names it: a PDF, PNG or JPEG file of the project, drawn at the widget's size. The exported page shows the same picture until the widget runs, with scripts off, and in print. A table is the exception in the PDF, which prints its first rows (`pdfrows=`); its `poster=` is for the page.

The path starts from the main file's folder, and `\graphicspath` does not apply to it. It may climb with `../` but not out of the project, where the exported page shows a placeholder instead. The file ends in `.pdf`, `.png`, `.jpg` or `.jpeg`, all lower or all upper case.

A widget with no `poster=`, or one whose file is missing or in another format, shows a box labelled "Interactive figure" in the PDF and on the page. The compile and the export each warn once about it, the compile on the widget's line of the source, and neither stops.

## What a widget may load

A widget is code, and it runs without asking, in the app and in the exported page. Its frame has no origin of its own, so it cannot act as the site around it or read that site's storage and logins.

**In the exported page** a widget may load anything from any site, and its links, forms and dialogs work. The exception is a runtime on the widget kit in a folder export, a built-in or [your own](RUNTIMES.md#runtimejson): it runs under the page's own policy, with no `eval`, and it loads nothing from other sites except an `https` page in a frame. Other sites see requests from the origin `null`, so a `fetch` works only where the server allows every origin. An exported paper can break when a site it loads from goes away: keep libraries and data in the widget's folder.

**In the app's Article tab** a widget has no network, because the tab runs the widgets of any project you open. Requests to other sites, links, downloads and forms are blocked there ([Limits](#limits)). Under a folder widget that asks for something from another site, a line names that site: "Loads from cdn.example.org. It works in the exported page." Check a widget that needs them with **File > Preview in Browser**.

### What is refused

| Refused | What you see | What to do |
| --- | --- | --- |
| another key, an `id` with a capital letter, a `\|` in `alt` or `poster`, an option with no value or given twice | an error on the widget's line that stops the compile | correct the widget |
| a widget folder with no `index.html`, one that is hidden or outside the project, the project's own folder, or a `:` or `\` in the path | an error on the widget's line that stops the export | move or rename the folder |
| a [hidden file](#a-folder-widget), such as `.env` | the export's warning names it | rename it, only if it may be published |
| a file outside the project | the export's warning names it | copy it into the project |
| a file that only a script, an `<a>` or an `<iframe>` names | the export's warning names it if it is in the folder, and it does not load | name it with a `<link rel="data">` |
| a `srcset` that names files, a module script that imports files, `@import` | an export warning | use `src`, or bundle into one file |
| what follows an unclosed `<script>`, `<style>` or `<!--` | an export warning | close it |
| a page and files of more than 64 MiB | the export stops | make the files smaller, or load them from another site |
| in the Article tab: requests to other sites, links, downloads, forms and `embed-open` | a line under the figure names the site of a request or an embed | use **File > Preview in Browser** |
| `fetch` from a site that does not allow every origin | `fetch` fails, with an error in the console | keep a copy of the data in the widget's folder |
| cookies, `localStorage` and the paper's page | an error in the script that asks for them, or no value | keep the widget's state in its own page |
| a link with `target="_top"` | the paper stays: nothing opens, or the link opens in a new tab | use `target="_blank"` |
| a download of a `data:` or `blob:` address, in a folder export in Firefox and Safari | nothing is saved, and the console has an error | export a single file, or link to the file on the web with `target="_blank"` |
| fullscreen, pointer lock, the camera, the microphone and the reader's location | the browser's call fails | none: the widget's page in a tab of its own is refused them too. A page shown with `embed-open` may go fullscreen |
| `navigator.clipboard.writeText` in Chromium browsers | the call fails | select the text and call `document.execCommand('copy')` in a click |
| `embed-open` with an address that is not `https://`, or a `rect` with no size | the widget hears `refused`, and the console gives the reason | correct the message |
| `embed-open` of a page of the paper's own site | the widget hears `refused`, and the console gives the reason | [link to it or use an `<iframe>`](#a-folder-widget) |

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
- A widget can send its own frame to a page of your site, where the page has no origin but may be sent the reader's cookies. `X-Frame-Options: SAMEORIGIN` and `frame-ancestors 'self'` let it in there, as the paper around it is your site's too. Serve a page that no widget may show with `X-Frame-Options: DENY` or `frame-ancestors 'none'`.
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

The theme tokens on those two selectors also reach every widget. A folder widget gets [the page's colours and fonts](#a-folder-widget) with the values they have when it loads and when the mode changes, those from `@media` included. A runtime gets every token, but none from `@media`. For example, `--m-cat-1` to `--m-cat-8` recolour each chart and Plotly figure that uses the paper's palette. Any CSS value works except a blank one or one with a backslash, `<`, `url(`, an unclosed quote or an unbalanced parenthesis or bracket, which is left out with a warning. Other rules style the page only. The PDF does not change.

## Limits

- Interactive papers are tested on Linux.
- Preview in Browser runs a paper's widgets with the network, whoever wrote them.
- The Article tab's block is tested on Linux only. It has three parts: the page's policy, a proxy address that nothing serves, which takes what the policy does not cover, and the removal of WebRTC, which uses no proxy. macOS and Windows have the same three. On Windows the webview uses no proxy for your own computer (`localhost`) or link-local addresses. A widget there can still open an empty connection to one of their ports; the policy stops any request.
