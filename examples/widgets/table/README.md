# Table

A table made from a CSV file. A heading sorts by its column, and the box above filters the rows. It uses no library.

```latex
\interactive[poster=figures/table.png, width=\linewidth, height=0.59\linewidth, id=fig-table,
  options={sort=Diameter}, alt={Size, gravity, day and moons of the planets and Pluto}]{widgets/table/}
```

## What to change

- **The data:** `planets.csv`, and its name in `index.html`. The first line holds the headings. A column of numbers is aligned right and sorts by value. It shows the decimals the file gives, so write as many in every row, and it groups thousands: 12104 reads 12,104. For a column of years, take `group` out of `app.js`. No value may hold a comma or a line break.
- **The names:** the table's `aria-label` and the filter's hint in `index.html`.
- **The option `sort`** is the start of the heading to sort by at first. Without it, the rows keep the file's order.

What an exported paper refuses a widget is listed in the guide, under [What is refused](https://github.com/WahahaYes/maleficium/blob/main/docs/INTERACTIVE-PAPERS.md#what-is-refused).

## What is in it

| File | Source | Licence |
| --- | --- | --- |
| `planets.csv` | [NASA's Planetary Fact Sheet](https://nssdc.gsfc.nasa.gov/planetary/factsheet/), updated 13 November 2026. The kinds are added. | a work of the US government, in the public domain |
