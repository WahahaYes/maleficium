# Chart

A scatter plot drawn by [Vega-Lite](https://vega.github.io/vega-lite/), with a button for each group and a choice of the vertical axis.

```latex
\interactive[poster=figures/chart.png, width=\linewidth, height=0.582\linewidth, id=fig-chart,
  options={y=bill_length_mm}, alt={Bill length of 342 penguins against flipper length}]{widgets/chart/}
```

## What to change

- **The data:** `penguins.csv`, and its name in `index.html`.
- **The columns:** the choices of the vertical axis are the `<option>`s in `index.html`. The horizontal axis and the groups are in `spec()` in `app.js`, the groups' buttons in `index.html`, and their colours in `style.css`. Each group needs a button.
- **The chart:** `spec()` is a Vega-Lite specification, so any of its [examples](https://vega.github.io/vega-lite/examples/) can take its place.
- **The option `y`** names the column the figure starts with. Without it, or with a name that is not there, the first one shows.
- **The poster:** run `python3 -m http.server` in this folder and open `http://localhost:8000/#y=bill_length_mm` in Firefox, in light mode and in a window about 700 pixels wide. Right-click beside the figure, choose **Take Screenshot**, then **Save full page**, and keep the picture as `figures/chart.png`. In the line above, `height` is its height over its width.

What an exported paper refuses a widget is listed in the guide, under [What is refused](https://github.com/WahahaYes/maleficium/blob/main/docs/INTERACTIVE-PAPERS.md#what-is-refused).

## What is in it

| File | Source | Licence |
| --- | --- | --- |
| `penguins.csv` | [palmerpenguins](https://github.com/allisonhorst/palmerpenguins), `inst/extdata/penguins.csv` (Horst, Hill and Gorman, 2020) | CC0 1.0 |
| `vendor/vega.min.js` | [vega 6.4.3](https://registry.npmjs.org/vega/-/vega-6.4.3.tgz), `build/vega.min.js`, sha256 `6169dcfaa45a2083ab6021de79a8846d91ce76757e79745407f822ac8c61ddfe` | BSD-3-Clause, `vendor/LICENSE-vega` |
| `vendor/vega-lite.min.js` | [vega-lite 6.5.0](https://registry.npmjs.org/vega-lite/-/vega-lite-6.5.0.tgz), `build/vega-lite.min.js`, sha256 `83e215e84e308ee8688fa6503ba0f1cf8a3c05c0d61df2841a0b92bf86809e00` | BSD-3-Clause, `vendor/LICENSE-vega-lite` |
| `vendor/vega-embed.min.js` | [vega-embed 8.0.0](https://registry.npmjs.org/vega-embed/-/vega-embed-8.0.0.tgz), `build/vega-embed.min.js`, sha256 `02a2199589849cce64a5014f23920fc3c8dc5b42d6636696678369546000d37e` | BSD-3-Clause, `vendor/LICENSE-vega-embed` |
