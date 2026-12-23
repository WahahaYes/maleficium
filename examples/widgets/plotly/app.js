const options = new URLSearchParams(location.hash.slice(1));
const buttons = [...document.querySelectorAll('[data-years]')];
const touch = matchMedia('(pointer: coarse)').matches;
let pressed = buttons.find((button) => button.dataset.years === options.get('years')) ?? buttons[0];
let rows = [];

// Plotly takes no CSS variables, so this gives a variable's colour as rgb().
function color(name) {
  document.body.style.outlineColor = `var(${name})`;
  return getComputedStyle(document.body).outlineColor;
}

// The chart, in Plotly's own language: https://plotly.com/javascript/reference/
function draw() {
  const start = new Date(rows.at(-1).month);
  start.setUTCFullYear(start.getUTCFullYear() - pressed.dataset.years);
  const shown = rows.filter((row) => new Date(row.month) > start);
  const values = shown.map((row) => row.average).filter(Number.isFinite);
  const line = (name, column, width, ink) => ({
    name,
    x: rows.map((row) => row.month),
    y: rows.map((row) => row[column]),
    line: { color: color(ink), width },
    hovertemplate: '%{y:.1f} ppm',
  });
  const axis = { gridcolor: color('--rule'), zeroline: false, automargin: true };
  Plotly.react(
    'view',
    [
      line('Monthly mean', 'average', 1.5, '--blue'),
      line('Seasonal cycle removed', 'trend', 2, '--orange'),
    ],
    {
      font: {
        family: getComputedStyle(document.body).fontFamily,
        size: 13,
        color: color('--ink'),
      },
      paper_bgcolor: color('--bg'),
      plot_bgcolor: color('--bg'),
      margin: { l: 8, r: 8, t: 0, b: 8 },
      legend: {
        orientation: 'h',
        x: 0,
        y: 1.02,
        yanchor: 'bottom',
        itemclick: false,
        itemdoubleclick: false,
      },
      hovermode: 'x unified',
      hoverlabel: { bgcolor: color('--bg'), bordercolor: color('--rule') },
      // A finger scrolls the page, and a mouse drags to zoom.
      dragmode: touch ? false : 'zoom',
      xaxis: {
        ...axis,
        showgrid: false,
        spikecolor: color('--muted'),
        spikedash: 'solid',
        spikethickness: 1,
        hoverformat: '%B %Y',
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
    // A double click undoes a zoom.
    document.getElementById('view').on('plotly_doubleclick', draw);
  });
// Draw again in the new colours when the light or dark mode changes.
function redraw() {
  if (rows.length) draw();
}
addEventListener('message', (event) => {
  if (event.data?.type === 'theme') redraw();
});
matchMedia('(prefers-color-scheme: dark)').addEventListener('change', redraw);
