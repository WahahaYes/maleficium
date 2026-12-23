const options = new URLSearchParams(location.hash.slice(1));
const filter = document.getElementById('filter');
const head = document.querySelector('thead');
const body = document.querySelector('tbody');
let names = [];
let rows = [];
let sorted = -1;
let down = false;

// Groups the digits from 10,000 up, so a year stays 2026.
const format = new Intl.NumberFormat('en', { useGrouping: 'min2', maximumFractionDigits: 20 });
const isNumber = (column) => rows.every((row) => row[column] !== '' && !isNaN(row[column]));

function cell(tag, text, column) {
  const element = document.createElement(tag);
  const number = text !== '' && isNumber(column);
  element.textContent = number ? format.format(text) : text;
  element.classList.toggle('number', isNumber(column));
  return element;
}

function draw() {
  [...head.querySelectorAll('th')].forEach((heading, column) => {
    heading.ariaSort = column === sorted ? (down ? 'descending' : 'ascending') : 'none';
  });
  const wanted = filter.value.toLowerCase();
  const shown = rows.filter((row) => row.join(' ').toLowerCase().includes(wanted));
  if (sorted >= 0) {
    const order = isNumber(sorted)
      ? (a, b) => a[sorted] - b[sorted]
      : (a, b) => a[sorted].localeCompare(b[sorted]);
    shown.sort((a, b) => (down ? order(b, a) : order(a, b)));
  }
  body.replaceChildren(
    ...shown.map((row) => {
      const line = document.createElement('tr');
      line.append(...row.map((text, column) => cell(column ? 'td' : 'th', text, column)));
      return line;
    }),
  );
  document.getElementById('count').textContent = `${shown.length} of ${rows.length} rows`;
}

// Sorts by a column: numbers from the largest and text from A, then the other way.
function sort(column) {
  down = column === sorted ? !down : isNumber(column);
  sorted = column;
  draw();
}

function headings() {
  const line = document.createElement('tr');
  names.forEach((name, column) => {
    const heading = cell('th', '', column);
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = name;
    button.addEventListener('click', () => sort(column));
    heading.append(button);
    line.append(heading);
  });
  head.replaceChildren(line);
}

filter.addEventListener('input', draw);
fetch(document.getElementById('rows').href)
  .then((file) => file.text())
  .then((text) => {
    [names, ...rows] = text
      .trim()
      .split(/\r?\n/)
      .map((line) => line.split(','));
    headings();
    const first = names.findIndex((name) => name.startsWith(options.get('sort')));
    if (first >= 0) sort(first);
    else draw();
  });
