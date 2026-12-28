# Chart

A scatter plot drawn by [Vega-Lite](https://vega.github.io/vega-lite/), with a button for each group and a choice of the vertical axis.

```latex
\interactive[poster=figures/chart.png, width=\linewidth, height=0.582\linewidth, id=fig-chart,
  options={y=bill_length_mm}, alt={Bill length of 342 penguins against flipper length}]{widgets/chart/}
```

## What to change

- **The data:** `penguins.csv`, and its name in `index.html`.
- **The columns:** the choices of the vertical axis are the `<option>`s in `index.html`. The horizontal axis and the groups are in `spec()` in `app.js`, the groups' buttons in `index.html`.
- **The groups:** a button's `data-species` is the group's name in the data, and its mark is the one the chart draws, so the two always agree. For a new group, copy a button, then change the name, the mark's `fill` and its path `d`, such as `M0-1 1 0 0 1-1 0Z` for a diamond. The path runs from -1 to 1. Add the colour in `style.css`, for light and for dark. A group with no button is drawn as grey crosses.
- **The chart:** `spec()` is a Vega-Lite specification, so any of its [examples](https://vega.github.io/vega-lite/examples/) can take its place.
- **The option `y`** names the column the figure starts with. Without it, or with a name that is not there, the first one shows.
- **The poster:** run `python3 -m http.server -b localhost` in the paper's folder and open `http://localhost:8000/widgets/chart/#y=bill_length_mm` in Firefox, in light mode and in a window about 700 pixels wide. Right-click below the figure and choose **Take Screenshot**. Point at the figure's left edge, where the dashed frame goes round all of it, click, and choose **Download**. Keep the picture as `figures/chart.png`. In the line above, `height` is its height over its width.

What an exported paper refuses a widget is listed in the guide, under [What is refused](https://github.com/WahahaYes/maleficium/blob/main/docs/INTERACTIVE-PAPERS.md#what-is-refused).

## What is in it

| File | Source | Licence |
| --- | --- | --- |
| `penguins.csv` | [palmerpenguins](https://github.com/allisonhorst/palmerpenguins), `inst/extdata/penguins.csv` (Horst, Hill and Gorman, 2020) | CC0 1.0 |
| `vendor/vega.min.js` | [vega 6.4.3](https://registry.npmjs.org/vega/-/vega-6.4.3.tgz), `build/vega.min.js`, sha256 `6169dcfaa45a2083ab6021de79a8846d91ce76757e79745407f822ac8c61ddfe` | BSD-3-Clause, `vendor/LICENSE-vega` |
| `vendor/vega-lite.min.js` | [vega-lite 6.5.0](https://registry.npmjs.org/vega-lite/-/vega-lite-6.5.0.tgz), `build/vega-lite.min.js`, sha256 `83e215e84e308ee8688fa6503ba0f1cf8a3c05c0d61df2841a0b92bf86809e00` | BSD-3-Clause, `vendor/LICENSE-vega-lite` |
| `vendor/vega-embed.min.js` | [vega-embed 8.0.0](https://registry.npmjs.org/vega-embed/-/vega-embed-8.0.0.tgz), `build/vega-embed.min.js`, sha256 `02a2199589849cce64a5014f23920fc3c8dc5b42d6636696678369546000d37e` | BSD-3-Clause, `vendor/LICENSE-vega-embed` |
