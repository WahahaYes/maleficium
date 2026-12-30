# Interactive papers

A paper stays a normal LaTeX document that compiles to the PDF a venue wants. It can also export a self-contained web page where figures are live. A live figure is a widget: a folder of your project with a web page in it, shown by `\interactive`. The PDF shows a picture in its place.

[examples/eye-gaze-interactive/](../examples/eye-gaze-interactive/) is a worked example: a published paper whose four figures are widgets, two of them one folder with different options.

## Setup

Projects made from a template already hold `maleficium-interactive.sty`. It is an ordinary project file. For an older project, click **Add it to the project** where the log says a compile lacks it, and the app puts its copy next to your main file and compiles again; or copy [the package](../embed-runtime/tex/maleficium-interactive.sty) there yourself. An agent does the same with the `scaffold` tool's `add_interactive_package` action. If a compile says the package is older than the app, delete the file and add the package again.

## A folder widget

`\interactive` shows a folder that holds an `index.html`. The folder is an ordinary web page: it needs nothing from Maleficium, any library can draw in it, and you can work on it in a browser from any local web server.

One thing differs from a page on the web: an export carries the files the page's HTML and CSS name. A file that only a script names, as in `fetch('scores.csv')`, is missed ([Files](#files)).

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

An export makes the page one self-contained document. It carries the files the page names by a relative path: `src` on scripts, images, video and audio, `poster` on a video, `href` on a `<link>`, and `url()` in a stylesheet or a `<style>`. A path may leave the folder with `../`. The page and its files come to at most 64 MiB, a file counted each time the page names it; a larger page stops the export. An address on another site stays as written ([What a widget may load](#what-a-widget-may-load)).

An export copies every file the paper and its widgets' pages name into the page, from outside the project and hidden files too, without a warning. Anyone you give the page to can read them.

- **Data:** name the file with `<link rel="data" id="scores" href="scores.csv">` and `fetch` that element's `href`, as above. The export cannot see a file that only a script names, so it does not carry it: the widget works from your web server and misses the file in the Article tab and in the exported page.
- **Libraries:** keep a library in the folder and name it with a `<script src>`. It then works offline, and after the site you took it from is gone. Use a build that is one classic script, often named `.min.js` or `.umd.js`.
- **Links and frames:** a file in an `<a href>` or an `<iframe src>` is not carried either. Name it with a `<link rel="data">` too. A script then gives the link's `href` to the `<a>`, or `fetch`es it and puts the text in the frame's `srcdoc`. The files a framed page names are not carried.
- **Downloads:** such an `<a>` with a `download` attribute saves the file in an exported page, and so does a link to a `data:` or `blob:` address that a script makes. The Article tab may not save it ([In the Article tab](#in-the-article-tab)).
- **Image sizes:** a `srcset` that names files is not carried. The export drops it with a warning, and the image's `src` shows.
- **Modules:** bundle a `type="module"` script that imports other files, and a stylesheet that uses `@import`, into one file first.
- **Unclosed tags:** the export reads a `<script>`, a `<style>` or a `<!--` that is not closed to the end of the page, and carries no file named after it. Write `&lt;` for a `<` that is text.
- **Warnings:** the export lists each path that names no file, each thing above that it left out, and each file of the folder that the page does not name. That last list leaves out the README, licences and hidden files.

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
- The browser's console gives the reason for a refusal.
- A video may not play in the app's Article tab ([In the Article tab](#in-the-article-tab)).
- The widget hears `open` when the reader adds the frame, before the page loads. A site that forbids framing gives `open` too, and the browser shows an empty box or an error there.
- The `rect` is in the widget's own pixels. The page covers what your widget draws there, and is cut off at the widget's edges.
- Open it on a click, as here, so that nothing loads from the other site before a reader asks. From then on that site sees the reader's IP address and browser.
- A page opened from disk sends no referrer, and a video site may refuse to play there. Check it from a web server.
- The other site can remove the page at any time. Keep a plain link to it in the caption.

## Posters

The PDF shows a still picture of each widget, its poster. `poster=` names it: a PDF, PNG or JPEG file, drawn at the widget's size. The exported page shows the same picture until the widget runs, with scripts off, and in print.

The path starts from the main file's folder, and `\graphicspath` does not apply to it. It may be absolute or climb with `../`, out of the project too. The file ends in `.pdf`, `.png`, `.jpg` or `.jpeg`, all lower or all upper case.

A widget with no `poster=`, or one whose file is missing or in another format, shows a box labelled "Interactive figure" in the PDF and on the page. The compile and the export each warn once about it, the compile on the widget's line of the source, and neither stops.

## What a widget may load

A widget is code, and it runs without asking, in the app and in the exported page. Its frame has no origin of its own, so it cannot act as the site around it or read that site's storage and logins.

A widget may load anything from any site, and its links, forms and dialogs work. On a click it may go fullscreen or lock the pointer. Other sites see requests from the origin `null`, so a `fetch` works only where the server allows every origin. An exported paper can break when a site it loads from goes away: a library or a data file kept in the widget's folder outlives its CDN.

### In the Article tab

The app's Article tab shows the page that its **Open in Browser** button and **File > Preview in Browser** open, but hides the "Download PDF" link: the PDF is in the tab beside it. It follows the app's light or dark theme, and like the page in a browser it reloads after a compile and keeps your place. A widget there has the network too. The app's window is not a browser, so a few things differ. Check them in the browser:

- A link that opens a new tab opens a web address in your browser and a `mailto:` address in your mail program, at most one a second. Any other address does nothing.
- A page shown with `embed-open` has no origin, so YouTube and Vimeo do not play.
- A widget's download is saved on Linux, but a second one of the same name fails. macOS and Windows are not tested.

### What is refused

| Refused | What you see | What to do |
| --- | --- | --- |
| another key, an `id` with a capital letter, a `\|` in `alt`, `poster` or the folder's path, an option with no value or given twice | an error on the widget's line that stops the compile | correct the widget |
| a widget folder with no `index.html`, a path that names no folder (`.`, `..` or `/`), or a `:` or `\` in the path | an error on the widget's line that stops the export | move or rename the folder |
| a widget folder at the path of another file of the export, such as one named `paper.pdf` or `index.html` | the export stops and names the path | rename the folder |
| a widget folder outside the project with the name of another widget's folder in the export | the export stops and names both | rename one |
| a file that only a script, an `<a>` or an `<iframe>` names | the export's warning names it if it is in the folder, and it does not load | name it with a `<link rel="data">` |
| a `srcset` that names files, a module script that imports files, `@import` | an export warning | use `src`, or bundle into one file |
| what follows an unclosed `<script>`, `<style>` or `<!--` | an export warning | close it |
| a page and files of more than 64 MiB | the export stops | make the files smaller, or load them from another site |
| `fetch` from a site that does not allow every origin | `fetch` fails, with an error in the console | keep a copy of the data in the widget's folder |
| cookies, `localStorage` and the paper's page | an error in the script that asks for them, or no value | keep the widget's state in its own page |
| a link with `target="_top"` | the paper stays: nothing opens, or the link opens in a new tab | use `target="_blank"` |
| the camera, the microphone and the reader's location | the browser's call fails | none: the widget's page in a tab of its own is refused them too |
| `navigator.clipboard.writeText` in Chromium browsers | the call fails | select the text and call `document.execCommand('copy')` in a click |
| `embed-open` with an address that is not `https://`, or a `rect` with no size | the widget hears `refused`, and the console gives the reason | correct the message |

## Preview and export

Each compile that succeeds also makes the paper's web page, in the app's own folder. **File > Preview in Browser** opens that page in your browser. Leave it open: when the page of a later compile is ready, it reloads and keeps your place. A compile that fails leaves the last page as it was. A change to a widget, a figure or the page's stylesheet alone shows after the next compile, or when you choose **Preview in Browser** again. To keep or share a page, export it.

**File > Export Paper Bundle** writes it as a folder, for a web server or to open from disk, outside your project.

The bundle's `index.html` is the paper reflowed for the screen, with each widget in place. `paper.pdf` is beside the page. LaTeX the converter can't read shows as raw source and is listed in the export's warnings. When the compiled PDF is older than the last compile, because that one failed or was cancelled, or ended while the page was being made, the export still goes through and a warning says so.

`\maleficiumpage` sets the page up. The PDF ignores it, and every option may be left out:

```latex
\maleficiumpage{
  contents = left,
  width = normal,
  pdflink = off,
  style = reader.css,
  description = {...},
  language = en
}
```

| Option | Value |
| --- | --- |
| `contents` | `left` (the default) sets the contents list beside the text when there is room, and in the text after the abstract otherwise. `top` sets it in the text, under the title. `off` drops it |
| `width` | `normal` (the default) keeps lines at a length that reads well. `full` gives the text and the figures the whole width |
| `pdflink` | `on` adds a "Download PDF" link under the title. `off` is the default |
| `style` | a stylesheet of yours: see [Styling the reader](#styling-the-reader) |
| `description` | the page's description for search and sharing, otherwise the abstract. Put it in braces |
| `language` | the page's language tag, such as `pt-BR`, used as written. `en` is the default |

An unknown option, or a value that `contents`, `width` or `pdflink` does not have, stops the compile with an error that names the ones there are.

Set `SOURCE_DATE_EPOCH` (seconds since 1970) in the environment that runs Maleficium, such as a site's build, and the export is reproducible: the same sources give a byte-identical bundle, PDF included. A paper that loads `hyperxmp`, as some journal classes do, still gets the time of the compile in its PDF's metadata. The PDF's dates and `\today` then show that moment. Without it, each compile stamps the PDF with the time it ran.

## Hosting a bundle

An exported bundle is a static site. Upload the folder, and let the site build add the chrome it needs. These anchors stay where they are, whatever version of Maleficium wrote the bundle:

- The head holds exactly one `<title>`. Add your head tags right after `</title>`. The paper's own description, when it has one, follows `</title>` too, after yours; a host that sets its own should remove `meta[name="description"]` from the bundle.
- The head names what made the page: `<meta name="generator" content="Maleficium …">`, with the version after it. An export replaces a folder that is not empty only when its `index.html` has that line and names no other generator, and then deletes everything in it. Export to a folder of its own, and copy it into your site from there.
- The page has exactly one `<main>` start tag, written `<main>` with no attributes, and one `</main>`, both children of `<body>`. Add top-of-page chrome, such as a back link or a banner, right after `<main>`, or set the page in your own layout: a masthead before `<main>`, a footer after `</main>`, a wrapper around both.
- `<main>`'s width, margins and padding are yours to set: any rule of yours on `main` wins over the reader's. The paper lays itself out in the width `<main>` has, not the window's: a paper with its contents on the `left` sets the list beside the text once `<main>` has 62rem inside its padding, and in the text, after the abstract, below that.
- The reader's rules style only what is inside `<main>` and the reader's own elements, whose classes start with `m-`. Chrome a host puts beside `<main>` inherits the body's font and colours and nothing else, apart from `box-sizing: border-box` on every element and smooth scrolling; set your own on your wrapper.
- A host with its own light and dark control sets `data-m-mode` on `<html>` to `light`, `dark` or `system` before the body loads, for example from a script after `</title>`. The reader then follows the attribute, page and widgets, whenever the host changes it, hides its own mode button and remembers nothing.
- The folder holds `paper.pdf` beside `index.html` whatever the paper asks, so a host can link it itself. A page with `pdflink = on` holds one `<a id="pdf-link">`, its download link.
- A widget can show a page of your site, in its own frame or with `embed-open`, and the browser may send the reader's cookies with it. `X-Frame-Options: SAMEORIGIN` and `frame-ancestors 'self'` let it in, as the paper around it is your site's too. Serve a page that no widget may show, such as one with account settings, with `X-Frame-Options: DENY` or `frame-ancestors 'none'`.
- `<footer class="m-colophon">`, the "Made with Maleficium" line, is the last thing inside `<main>`, so chrome a host adds after `</main>` follows it. A host may remove it, for example from a feed.

A new version never moves those anchors, changes the mode attribute, lets the reader's rules out of `<main>` or takes `<main>`'s box back from the host. The rest of the reader's markup and classes may change between versions.

## Styling the reader

The reader has light and dark modes. To restyle it, name a stylesheet in your source:

```latex
\maleficiumpage{style = reader.css}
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

It applies after the reader's own rules. Set the `--m-*` variables for both modes. The stylesheet, and the fonts and images its `url()`s name, may be outside the project; they are inlined so the page works offline. The path may hold spaces and accents, but no quotes and none of `|`, `\`, `{`, `}`, `#`, `$`, `%`, `&`, `^` and `~`. An address on another site stays as written, and the page then needs that site. A file that is not there is named in a warning. Of files of your own, only those in `url()` are inlined: put the rules of a stylesheet that `@import` names into this one.

The colours, fonts, `--m-size-base` and `--m-radius` also reach every widget. A widget gets [the page's colours and fonts](#colours-and-fonts) with the values they have when it loads and when the mode changes, those from `@media` included. Nothing reports a misspelt variable name or a value CSS cannot use. Other rules style the page only. The PDF does not change.

A graphic, a poster or a TikZ drawing that stands alone sits on the paper's own colour in both modes: the one `\pagecolor` sets after the package loads, or white. A stylesheet can set it as `--m-paper`. A drawing without labels whose every line and shape has a colour of its own has no ground. Neither has one in a line of text, a plain table's cell or a caption, where what its author gave no colour takes the text's, or stays black when the drawing fills a shape with a colour. In a figure's line of text, one that has a label or leaves a line or shape without a colour still has the ground when it is 40 px or more in height or width. A widget's frame has the page's background, `--m-color-bg`.

## Limits

- Interactive papers are tested on Linux.
