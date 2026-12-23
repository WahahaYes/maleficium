# Interactive papers

A paper stays a normal LaTeX document that compiles to the PDF a venue wants. It can also export a self-contained web page where figures are live. A live figure is a widget: a folder of your project with a web page in it, shown by `\interactive`. The PDF shows a picture in its place.

[examples/eye-gaze-interactive/](../examples/eye-gaze-interactive/) is a worked example: a published paper whose four figures are widgets, two of them one folder with different options.

## Setup

Projects made from a template already hold `maleficium-interactive.sty`. It is an ordinary project file. For an older project, click **Add it to the project** where the log or the pre-compile warnings say it is missing, and the app puts its copy next to your main file and compiles again; or copy [the package](../embed-runtime/tex/maleficium-interactive.sty) there yourself. An agent does the same with the `scaffold` tool's `add_interactive_package` action. If a compile says the package is older than the app, delete the file and add the package again.

## A folder widget

`\interactive` shows a folder of the project that holds an `index.html`. The folder is an ordinary web page: it needs nothing from Maleficium, any library can draw in it, and you can work on it in a browser from any local web server.

Two things differ from a page on the web:

- **An export carries the files the page's HTML and CSS name.** A file that only a script names, as in `fetch('scores.csv')`, is missed ([Files](#files)).
- **In the app's Article tab a widget is offline.** It loads its own files and nothing from another site ([What a widget may load](#what-a-widget-may-load)).

This widget draws a bar for each row of a CSV file:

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

### Example folders

[examples/widgets/](../examples/widgets/) holds six folders to start from. Copy one into your project, name it with `\interactive`, and change it: it is yours. Its README gives the line of LaTeX, says what to change, and names the source of each file.

| Folder | Shows | Library |
| --- | --- | --- |
| [chart](../examples/widgets/chart/) | a scatter plot of a CSV file, with a button for each group | Vega-Lite |
| [plotly](../examples/widgets/plotly/) | a long time series to zoom into | Plotly |
| [model](../examples/widgets/model/) | a 3D model from a glTF file | three.js |
| [table](../examples/widgets/table/) | a CSV file as a table that sorts and filters | none |
| [video](../examples/widgets/video/) | a video file, with buttons that jump to its moments | none |
| [youtube](../examples/widgets/youtube/) | a YouTube video, loaded when a reader presses play | none |

A library's files are in the folder's `vendor/`, with their licences, so nothing loads from another site. To see a folder on its own, serve it from a local web server, for example `python3 -m http.server -b localhost`, and open its `index.html`. A picture of it there makes its poster. That server cannot jump to a moment of a video in Chromium, so open the video folder's `index.html` from disk.

### Keys

`\interactive` takes `poster`, `width`, `height`, `id`, `alt` and `options`. `poster` is [the picture in the PDF](#posters), and `width` and `height` are its size. `alt` is the widget's text alternative in the exported page: a widget without it compiles with a warning and gets an empty one. An `id` is made of lower-case letters, digits and hyphens, and starts and ends with a letter or a digit. `alt`, `poster` and the folder's path hold no `|`. Another key, or a value that breaks these rules, stops the compile. A folder the widget cannot use is an error on its line, which stops the export but not the PDF ([What is refused](#what-is-refused)).

`options` are for the page alone, and arrive as text in its address: `new URLSearchParams(location.hash.slice(1)).get('model')`. Write `\#`, `\%`, `\&`, `\_`, `\$`, `\{` and `\}` for those characters, and put a value that holds a comma in braces. Each option has a value (`x=` for an empty one) and is given once. An accent or a symbol, such as `\'e`, `\textdegree` or `\ldots`, arrives as its character. Any other command goes and leaves the text it holds: `\textbf{ours}` arrives as `ours`. A length is text too, so `\hspace{1cm}` leaves `1cm`. Any number of figures may show one folder with different options, and an export holds the folder's page once.

### Files

An export makes the page one self-contained document. It carries the files the page names by a relative path: `src` on scripts, images, video and audio, `poster` on a video, `href` on a `<link>`, and `url()` in a stylesheet or a `<style>`. A path may leave the folder with `../` but not the project. The page and its files come to at most 64 MiB, a file counted each time the page names it; a larger page stops the export. An address on another site stays as written ([What a widget may load](#what-a-widget-may-load)).

- **Data:** name the file with `<link rel="data" id="scores" href="scores.csv">` and `fetch` that element's `href`, as above. The export cannot see a file that only a script names, so it does not carry it: the widget works from your web server and misses the file in the Article tab and in the exported page.
- **Libraries:** keep a library in the folder and name it with a `<script src>`. It then works in the Article tab, and in the exported page after the site you took it from is gone. Use a build that is one classic script, often named `.min.js` or `.umd.js`.
- **Links and frames:** a file of the project in an `<a href>` or an `<iframe src>` is not carried either. Name it with a `<link rel="data">` too. A script then gives the link's `href` to the `<a>`, or `fetch`es it and puts the text in the frame's `srcdoc`. The files a framed page names are not carried.
- **Downloads:** such an `<a>` with a `download` attribute saves the file in an exported page, and so does a link to a `data:` or `blob:` address that a script makes. The Article tab blocks downloads.
- **Hidden files:** a file is hidden when its name, or the name of a folder on its path, starts with a dot, as in `.env` and `.git/config`. A link to a hidden file counts as one too. The page never carries one, because hidden files often hold keys and tokens and an exported page is public. To use such a file, give it another name, and only if it may be published.
- **Image sizes:** a `srcset` that names files is not carried. The export drops it with a warning, and the image's `src` shows.
- **Modules:** bundle a `type="module"` script that imports other files, and a stylesheet that uses `@import`, into one file first.
- **Unclosed tags:** the export reads a `<script>`, a `<style>` or a `<!--` that is not closed to the end of the page, and carries no file named after it. Write `&lt;` for a `<` that is text.
- **Warnings:** the export lists each path that names no file or a hidden one, each file of the folder that it did not carry, apart from the README, licences and hidden files, and each thing above that it left out.

### Colours and fonts

The page's root element gets the reader's colour mode, as `data-theme="light"` or `"dark"` and as `color-scheme`, and these custom properties:

- `--m-color-bg`, `--m-color-surface`, `--m-color-text`, `--m-color-muted`, `--m-color-rule`, `--m-color-link`, `--m-color-accent`, `--m-color-target`, `--m-color-error`, `--m-color-error-bg`, `--m-color-warning`
- `--m-font-body`, `--m-font-heading`, `--m-font-mono`, `--m-font-math`, `--m-size-base`, `--m-radius`

They change when a reader changes the mode, so CSS that uses them follows on its own. Give each a fallback, as in `var(--m-color-text, #222)`, for the page opened outside a paper. A script that draws with a colour listens for the message of type `theme` and draws again: the root holds the new values by then. The font names are the paper's, and the font files are not in your page. Name your own with `@font-face`.

### Size

The figure sets the widget's width and the page's content sets its height, from 120 pixels up to 960 or twice the window's height, whichever is larger. A canvas or a map needs a height of its own. One that fills its frame (`height: 100vh`) keeps the poster's shape. The reader sees the poster until the page and what it names have loaded.

### A page over a widget, such as a video player

A widget's frame has no origin, and some sites do not run in it, YouTube and Vimeo among them. The widget can ask the reader to show such a page over it instead:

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
- The address starts with `https://`. It may be a page of the paper's own site, which runs there as itself, with the reader's cookies.
- The app's Article tab refuses every page, and a line under the figure names its site. Everywhere else the browser's console gives the reason for a refusal.
- The widget hears `open` when the reader adds the frame, before the page loads. A site that forbids framing gives `open` too, and the browser shows an empty box or an error there.
- The `rect` is in the widget's own pixels. The page covers what your widget draws there, and is cut off at the widget's edges.
- Open it on a click, as here, so that nothing loads from the other site before a reader asks. From then on that site sees the reader's IP address and browser.
- A page opened from disk sends no referrer, and a video site may refuse to play there. Check it from a web server.
- The other site can remove the page at any time. Keep a plain link to it in the caption.

## Posters

The PDF shows a still picture of each widget, its poster. `poster=` names it: a PDF, PNG or JPEG file of the project, drawn at the widget's size. The exported page shows the same picture until the widget runs, with scripts off, and in print.

The path starts from the main file's folder, and `\graphicspath` does not apply to it. It may climb with `../` but not out of the project, where the exported page shows a placeholder instead. The file ends in `.pdf`, `.png`, `.jpg` or `.jpeg`, all lower or all upper case.

A widget with no `poster=`, or one whose file is missing or in another format, shows a box labelled "Interactive figure" in the PDF and on the page. The compile and the export each warn once about it, the compile on the widget's line of the source, and neither stops.

## What a widget may load

A widget is code, and it runs without asking, in the app and in the exported page. Its frame has no origin of its own, so it cannot act as the site around it or read that site's storage and logins.

**In the exported page** a widget may load anything from any site, and its links, forms and dialogs work. On a click it may go fullscreen or lock the pointer. Other sites see requests from the origin `null`, so a `fetch` works only where the server allows every origin. An exported paper can break when a site it loads from goes away: a library or a data file kept in the widget's folder outlives its CDN.

**In the app's Article tab** a widget is offline, because the tab runs the widgets of any project you open. Requests to other sites, links, downloads, forms, fullscreen and pointer lock are blocked there ([Limits](#limits)). Under a widget that asks for something from another site, a line names that site: "Loads from cdn.example.org. It works in the exported page." Check a widget that needs them with **File > Preview in Browser**.

### What is refused

| Refused | What you see | What to do |
| --- | --- | --- |
| another key, an `id` with a capital letter, a `\|` in `alt`, `poster` or the folder's path, an option with no value or given twice | an error on the widget's line that stops the compile | correct the widget |
| a widget folder with no `index.html`, one that is hidden or outside the project, the project's own folder, or a `:` or `\` in the path | an error on the widget's line that stops the export | move or rename the folder |
| a widget folder at the path of another file of a folder export, such as one named `paper.pdf` or `index.html` | the export stops and names the path | rename the folder |
| a [hidden file](#files), such as `.env` | the export's warning names it | rename it, only if it may be published |
| a file outside the project | the export's warning names it | copy it into the project |
| a file that only a script, an `<a>` or an `<iframe>` names | the export's warning names it if it is in the folder, and it does not load | name it with a `<link rel="data">` |
| a `srcset` that names files, a module script that imports files, `@import` | an export warning | use `src`, or bundle into one file |
| what follows an unclosed `<script>`, `<style>` or `<!--` | an export warning | close it |
| a page and files of more than 64 MiB | the export stops | make the files smaller, or load them from another site |
| in the Article tab: requests to other sites, links, downloads, forms, fullscreen, pointer lock and `embed-open` | a line under the figure names the site of a request or an embed | use **File > Preview in Browser** |
| `fetch` from a site that does not allow every origin | `fetch` fails, with an error in the console | keep a copy of the data in the widget's folder |
| cookies, `localStorage` and the paper's page | an error in the script that asks for them, or no value | keep the widget's state in its own page |
| a link with `target="_top"` | the paper stays: nothing opens, or the link opens in a new tab | use `target="_blank"` |
| the camera, the microphone and the reader's location | the browser's call fails | none: the widget's page in a tab of its own is refused them too |
| `navigator.clipboard.writeText` in Chromium browsers | the call fails | select the text and call `document.execCommand('copy')` in a click |
| `embed-open` with an address that is not `https://`, or a `rect` with no size | the widget hears `refused`, and the console gives the reason | correct the message |

## Preview and export

**File > Preview in Browser** opens the paper in your browser. **File > Export Paper Bundle** writes it as a folder (for a web server) or one file (for email or opening from disk). Neither writes into your project.

The bundle's `index.html` is the paper reflowed for the screen, with each widget in place. A folder ships `paper.pdf` beside the page; a single file carries the PDF only when the page links it. LaTeX the converter can't read shows as raw source and is listed in the export's warnings.

`\maleficiumcontents` places the reflowed article's contents list: `left` (the default) sets it beside the text when there is room and in the text, after the abstract, otherwise; `margin` does the same but keeps the text centered and hangs the list in the margin to its left, which suits a host that centers its own content around the paper (with `\maleficiummeasure{full}` the text leaves no margin, so the list stays in the text); `top` sets it in the text under the title, before the abstract; `inline` in the text after the abstract; `off` drops it. In the text the list is always open.

`\maleficiumpdflink` adds a "Download PDF" link to the page: `top` sets it under the title, before the abstract and a top contents list; `end` at the end of the article, just before the colophon; `off`, the default, shows none.

Three optional commands fill the page's head for search and sharing. `\maleficiumdescription{...}` sets its description, which is otherwise the abstract. `\maleficiumlanguage{pt-BR}` sets its language tag, `en` when absent. `\maleficiumcanonical{https://example.org/posts/paper/}` adds a canonical link, for a paper you post at one address; write `%` in it as `\%`. The PDF ignores all three. The page uses the language and url as written.

Set `SOURCE_DATE_EPOCH` (seconds since 1970) in the environment that runs Maleficium, such as a site's build, and the export is reproducible: the same sources give a byte-identical bundle, PDF included. The PDF's dates and `\today` then show that moment. Without it, each compile stamps the PDF with the time it ran.

## Hosting a bundle

An exported bundle is a static site. Upload the folder, or the one file, and let the site build add the chrome it needs. These anchors stay where they are, whatever version of Maleficium wrote the bundle:

- The head holds exactly one `<title>`. Add your head tags right after `</title>`. The paper's own description and canonical link, when it has them, follow `</title>` too, after yours; a host that sets its own should remove `meta[name="description"]` and `link[rel="canonical"]` from the bundle.
- The head names what made the page: `<meta name="generator" content="Maleficium …">`, with the version, and with `(folder)` after it in a folder. An export replaces a folder that is not empty only when its `index.html` has that line with `(folder)` and names no other generator, and then deletes everything in it. Export to a folder of its own, and copy it into your site from there.
- The page has exactly one `<main>` start tag, written `<main>` with no attributes, and one `</main>`, both children of `<body>`. Add top-of-page chrome, such as a back link or a banner, right after `<main>`, or set the page in your own layout: a masthead before `<main>`, a footer after `</main>`, a wrapper around both.
- `<main>`'s width, margins and padding are yours to set: any rule of yours on `main` wins over the reader's. The paper lays itself out in the width `<main>` has, not the window's: a paper with its contents on the `left` sets the list beside the text once `<main>` has 62rem inside its padding, and in the text, after the abstract, below that; with `margin`, from 74rem.
- The reader's rules style only what is inside `<main>` and the reader's own elements, whose classes start with `m-`. Chrome a host puts beside `<main>` inherits the body's font and colours and nothing else, apart from `box-sizing: border-box` on every element and smooth scrolling; set your own on your wrapper.
- A host with its own light and dark control sets `data-m-mode` on `<html>` to `light`, `dark` or `system` before the body loads, for example from a script after `</title>`. The reader then follows the attribute, page and widgets, whenever the host changes it, hides its own mode button and remembers nothing.
- A folder ships `paper.pdf` beside `index.html` whatever the paper asks, so a host can link it itself. A page with `\maleficiumpdflink` holds one `<a id="pdf-link">`, its download link.
- A widget can show a page of your site, in its own frame or with `embed-open`, and the browser may send the reader's cookies with it. `X-Frame-Options: SAMEORIGIN` and `frame-ancestors 'self'` let it in, as the paper around it is your site's too. Serve a page that no widget may show, such as one with account settings, with `X-Frame-Options: DENY` or `frame-ancestors 'none'`.
- `<footer class="m-colophon">`, the "Made with Maleficium" line, is the last thing inside `<main>`, so chrome a host adds after `</main>` follows it. A host may remove it, for example from a feed.
- A folder's `Content-Security-Policy` is the first element in `<head>`, before the charset and the title; a single file has none. It allows inline styles, so a host's `<style>` works. JSON-LD (`<script type="application/ld+json">`) is data the browser never runs, so the policy does not block it.

A new version never moves those anchors, changes the mode attribute, lets the reader's rules out of `<main>` or takes `<main>`'s box back from the host. The rest of the reader's markup and classes may change between versions.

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

The colours, fonts, `--m-size-base` and `--m-radius` also reach every widget. A widget gets [the page's colours and fonts](#colours-and-fonts) with the values they have when it loads and when the mode changes, those from `@media` included. Nothing reports a misspelt variable name or a value CSS cannot use. Other rules style the page only. The PDF does not change.

A graphic, a TikZ drawing or a poster sits on the paper's own colour in both modes: the one `\pagecolor` sets after the package loads, or white. A stylesheet can set it as `--m-paper`. A widget's frame has the page's background, `--m-color-bg`.

## Limits

- Interactive papers are tested on Linux.
- Preview in Browser runs a paper's widgets with the network, whoever wrote them.
- The Article tab's block is tested on Linux only. It has three parts: the page's policy, a proxy address that nothing serves, which takes what the policy does not cover, and the removal of WebRTC, which uses no proxy. macOS and Windows have the same three. On Windows the webview uses no proxy for your own computer (`localhost`) or link-local addresses. A widget there can still open an empty connection to one of their ports; the policy stops any request.
