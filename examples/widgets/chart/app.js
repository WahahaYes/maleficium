const options = new URLSearchParams(location.hash.slice(1));
const y = document.getElementById('y');
const species = [...document.querySelectorAll('[data-species]')];
const names = species.map((button) => button.dataset.species);
let csv = '';

// The colour or shape of each group, from its button's mark, or `other` for a group with no button.
function look(attribute, other) {
  const range = species.map((button) => button.querySelector('path').getAttribute(attribute));
  return {
    condition: {
      test: { field: 'species', oneOf: names },
      field: 'species',
      legend: null,
      scale: { domain: names, range },
    },
    value: other,
  };
}

// The chart, in Vega-Lite's own language: https://vega.github.io/vega-lite/docs/
// A CSS variable works as a colour, so the chart follows the page's.
function spec() {
  const title = y.selectedOptions[0].text;
  const off = species.filter((button) => button.ariaPressed === 'false');
  const faded = off.map((button) => button.dataset.species);
  const text = { labelColor: 'var(--ink)', titleColor: 'var(--ink)' };
  return {
    description: `Penguins: ${title} against flipper length, by species`,
    width: 'container',
    height: 'container',
    background: 'transparent',
    data: { values: csv, format: { type: 'csv' } },
    mark: { type: 'point', filled: true, size: 55 },
    encoding: {
      x: {
        field: 'flipper_length_mm',
        type: 'quantitative',
        title: 'Flipper length (mm)',
        scale: { zero: false },
      },
      y: { field: y.value, type: 'quantitative', title, scale: { zero: false } },
      color: look('fill', 'var(--muted)'),
      shape: look('d', 'cross'),
      opacity: { condition: { test: { field: 'species', oneOf: faded }, value: 0.08 }, value: 0.8 },
      tooltip: [
        { field: 'species', title: 'Species' },
        { field: 'island', title: 'Island' },
        { field: 'flipper_length_mm', title: 'Flipper length (mm)' },
        { field: y.value, title },
      ],
    },
    config: {
      font: getComputedStyle(document.body).fontFamily,
      view: { stroke: null },
      axis: {
        ...text,
        labelFontSize: 13,
        titleFontSize: 13,
        titleFontWeight: 'normal',
        titlePadding: 10,
        labelPadding: 6,
        gridColor: 'var(--rule)',
        domain: false,
        ticks: false,
        tickCount: 6,
      },
    },
  };
}

function draw() {
  vegaEmbed('#view', spec(), { actions: false, renderer: 'svg' });
}

for (const button of species) {
  button.addEventListener('click', () => {
    button.ariaPressed = button.ariaPressed !== 'true';
    draw();
  });
}
y.addEventListener('change', draw);
y.value = options.get('y');
if (!y.value) y.selectedIndex = 0;

fetch(document.getElementById('penguins').href)
  .then((file) => file.text())
  .then((text) => {
    csv = text;
    draw();
  });
// The paper's fonts may arrive after the first drawing.
addEventListener('message', (event) => {
  if (event.data?.type === 'theme' && csv) draw();
});
