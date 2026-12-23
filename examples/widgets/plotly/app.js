const options = new URLSearchParams(location.hash.slice(1));
const buttons = [...document.querySelectorAll('[data-years]')];
const keys = [...document.querySelectorAll('[data-column]')];
const touch = matchMedia('(pointer: coarse)').matches;
let pressed = buttons.find((button) => button.dataset.years === options.get('years')) ?? buttons[0];
let rows = [];

// Plotly takes no CSS variables, so this gives a variable's colour as rgb().
function color(name) {
  document.body.style.outlineColor = `var(${name})`;
  return getComputedStyle(document.body).outlineColor;
}

// Writes a row's month and values above the chart.
function show(row) {
  const month = { month: 'long', year: 'numeric', timeZone: 'UTC' };
  document.getElementById('month').textContent = new Date(row.month).toLocaleDateString(
    'en',
    month,
  );
  for (const key of keys) {
    const value = row[key.dataset.column];
    key.querySelector('b').textContent = isNaN(value) ? 'no value' : `${value.toFixed(1)} ppm`;
  }
}

// The chart, in Plotly's own language: https://plotly.com/javascript/reference/
function draw() {
  const start = new Date(rows.at(-1).month);
  start.setUTCFullYear(start.getUTCFullYear() - pressed.dataset.years);
  const shown = rows.filter((row) => new Date(row.month) > start);
  const values = shown.map((row) => row.average).filter(Number.isFinite);
  const lines = keys.map((key) => ({
    x: rows.map((row) => row.month),
    y: rows.map((row) => row[key.dataset.column]),
    line: { color: getComputedStyle(key.querySelector('i')).backgroundColor, width: 2 },
    hoverinfo: 'none', // show() writes the values
  }));
  const axis = { gridcolor: color('--rule'), zeroline: false, automargin: true };
  Plotly.react(
    'view',
    lines,
    {
      font: {
        family: getComputedStyle(document.body).fontFamily,
        size: 13,
        color: color('--ink'),
      },
      paper_bgcolor: color('--bg'),
      plot_bgcolor: color('--bg'),
      margin: { l: 8, r: 8, t: 8, b: 8 },
      showlegend: false,
      hovermode: 'x',
      // A finger scrolls the page, and a mouse drags to zoom.
      dragmode: touch ? false : 'zoom',
      xaxis: {
        ...axis,
        showgrid: false,
        showspikes: true,
        spikemode: 'across',
        spikesnap: 'hovered data',
        spikecolor: color('--muted'),
        spikedash: 'solid',
        spikethickness: 1,
        range: [shown[0].month, shown.at(-1).month],
      },
      yaxis: {
        ...axis,
        title: { text: 'CO₂ in air (ppm)', standoff: 12, font: { size: 13 } },
        range: [Math.min(...values) - 2, Math.max(...values) + 2],
      },
    },
    { displayModeBar: false, responsive: true, doubleClick: false },
  );
  for (const button of buttons) button.ariaPressed = button === pressed;
}

for (const button of buttons) {
  button.addEventListener('click', () => {
    pressed = button;
    draw();
  });
}

fetch(document.getElementById('co2').href)
  .then((file) => file.text())
  .then((text) => {
    const lines = text.trim().split(/\r?\n/).slice(1);
    rows = lines.map((line) => {
      const [month, average, trend] = line.split(',');
      // A blank cell is not a number, which leaves a gap in the line.
      return { month, average: parseFloat(average), trend: parseFloat(trend) };
    });
    draw();
    show(rows.at(-1));
    const view = document.getElementById('view');
    const showPoint = ({ points }) => show(rows[points[0].pointIndex]);
    view.on('plotly_hover', showPoint);
    view.on('plotly_click', showPoint); // a tap, whose month stays
    if (!touch) view.on('plotly_unhover', () => show(rows.at(-1)));
    // A double click undoes a zoom.
    view.on('plotly_doubleclick', draw);
  });
// Draw again in the new colours when the light or dark mode changes.
function redraw() {
  if (rows.length) draw();
}
addEventListener('message', (event) => {
  if (event.data?.type === 'theme') redraw();
});
matchMedia('(prefers-color-scheme: dark)').addEventListener('change', redraw);
