const options = new URLSearchParams(location.hash.slice(1));
const buttons = [...document.querySelectorAll('[data-years]')];
const touch = matchMedia('(pointer: coarse)').matches;
let years = options.get('years') ?? '100';
let rows = [];

// Plotly takes no CSS variables, so this gives a variable's colour as rgb().
function color(name) {
  document.body.style.outlineColor = `var(${name})`;
  return getComputedStyle(document.body).outlineColor;
}

// The chart, in Plotly's own language: https://plotly.com/javascript/reference/
function draw() {
  const shown = rows.slice(-12 * years);
  const values = shown.map((row) => row.average);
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
      paper_bgcolor: 'transparent',
      plot_bgcolor: 'transparent',
      margin: { l: 8, r: 8, t: 0, b: 8 },
      legend: { orientation: 'h', x: 0, y: 1.02, yanchor: 'bottom', itemclick: false },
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
    { displayModeBar: false, responsive: true },
  );
  for (const button of buttons) button.ariaPressed = button.dataset.years === years;
}

for (const button of buttons) {
  button.addEventListener('click', () => {
    years = button.dataset.years;
    draw();
  });
}

fetch(document.getElementById('co2').href)
  .then((file) => file.text())
  .then((text) => {
    const lines = text.trim().split('\n').slice(1);
    rows = lines.map((line) => {
      const [month, average, trend] = line.split(',');
      return { month, average: Number(average), trend: Number(trend) };
    });
    draw();
  });
// Draw again in the new colours when the light or dark mode changes.
function redraw() {
  if (rows.length) draw();
}
addEventListener('message', (event) => {
  if (event.data?.type === 'theme') redraw();
});
matchMedia('(prefers-color-scheme: dark)').addEventListener('change', redraw);
