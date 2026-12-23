# Plotly

A long time series drawn by [Plotly](https://plotly.com/javascript/). Buttons show all of it or its last years, and a drag zooms in. The line above the chart gives the values of the month you point at or tap, and of the latest month at first. A double click goes back to the button's years.

```latex
\interactive[poster=figures/plotly.png, width=\linewidth, height=0.582\linewidth, id=fig-plotly,
  options={years=20}, alt={Carbon dioxide at Mauna Loa by month over the last 20 years}]{widgets/plotly/}
```

## What to change

- **The data:** `co2.csv`, its name in `index.html`, and its columns where `app.js` reads them. The rows go from the oldest to the newest, and their dates read `2026-11` or `2026-11-30`. A blank cell leaves a gap.
- **The lines:** each entry of the key in `index.html` names a column and holds its colour and its text. For another line, add an entry, and read its column in `app.js`.
- **The chart:** `draw()` in `app.js` gives Plotly its lines and its layout, and `show()` writes the values with their unit.
- **The buttons:** each has its number of years in `index.html`.
- **Other kinds of chart:** this build of Plotly draws lines, points, bars and pies. For heatmaps or 3D, replace the file in `vendor/` with another [build](https://github.com/plotly/plotly.js/blob/master/dist/README.md) and its name in `index.html`.
- **The option `years`** picks the button the figure starts with. Without it, or with a number no button has, all years show.
- **The poster:** run `python3 -m http.server -b localhost` in the paper's folder and open `http://localhost:8000/widgets/plotly/#years=20` in Firefox, in light mode and in a window about 700 pixels wide. Right-click below the figure and choose **Take Screenshot**. Point at the figure's left edge, where the dashed frame goes round all of it, click, and choose **Download**. Keep the picture as `figures/plotly.png`. In the line above, `height` is its height over its width.

What an exported paper refuses a widget is listed in the guide, under [What is refused](https://github.com/WahahaYes/maleficium/blob/main/docs/INTERACTIVE-PAPERS.md#what-is-refused).

## What is in it

| File | Source | Licence |
| --- | --- | --- |
| `co2.csv` | [NOAA Global Monitoring Laboratory](https://gml.noaa.gov/ccgg/trends/data.html), `co2_mm_mlo.csv` of 16 December 2026: the month, `average` and `deseasonalized` columns. Scripps Institution of Oceanography measured the months before May 1974. | US government data, free to use; NOAA asks for credit, as below |
| `vendor/plotly-basic.min.js` | [plotly.js-basic-dist-min 4.4.0](https://registry.npmjs.org/plotly.js-basic-dist-min/-/plotly.js-basic-dist-min-4.4.0.tgz), sha256 `44e26bc902faadbc2742acd5a2ecc17a05f9c92f2f3374dd4a298a2780ec414e` | MIT, `vendor/LICENSE` |

NOAA asks a paper that uses the Mauna Loa data to credit "Dr. Xin Lan, NOAA/GML (gml.noaa.gov/ccgg/trends/) and Dr. Ralph Keeling, Scripps Institution of Oceanography (scrippsco2.ucsd.edu/)". Its file notes that the volcano's eruption stopped the measurements there: those from December 2022 to 4 July 2023 are from Maunakea, about 21 miles north. Missing months are interpolated.
