const options = new URLSearchParams(location.hash.slice(1));
const filter = document.getElementById('filter');
const head = document.querySelector('thead');
const body = document.querySelector('tbody');
let names = [];
let rows = [];
let numeric = []; // for each column, whether it holds numbers
let sorted = -1;
let down = false;

// 12104 as 12,104. The decimals stay as the file writes them.
const group = (text) => text.replace(/^-?\d+/, (whole) => whole.replace(/\B(?=(\d{3})+$)/g, ','));

function cell(tag, text, column) {
  const element = document.createElement(tag);
  element.textContent = numeric[column] ? group(text) : text;
  element.classList.toggle('number', numeric[column]);
  return element;
}

// Compares two rows by the sorted column. A blank goes last either way.
function order(rowA, rowB) {
  const [a, b] = [rowA[sorted], rowB[sorted]];
  if (a === '' || b === '') return (a === '') - (b === '');
  const up = numeric[sorted] ? a - b : a.localeCompare(b);
  return down ? -up : up;
}

function draw() {
  [...head.querySelectorAll('th')].forEach((heading, column) => {
    heading.ariaSort = column === sorted ? (down ? 'descending' : 'ascending') : 'none';
  });
  const wanted = filter.value.toLowerCase();
  const shown = rows.filter((row) => row.join(' ').toLowerCase().includes(wanted));
  if (sorted >= 0) shown.sort(order);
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
  down = column === sorted ? !down : numeric[column];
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
    const lines = text.trim().split(/[\r\n]+/);
    names = lines[0].split(',');
    rows = lines.slice(1).map((line) => {
      const cells = line.split(',');
      return names.map((_, column) => cells[column]?.trim() ?? '');
    });
    numeric = names.map((_, column) => rows.every((row) => !isNaN(row[column])));
    headings();
    const first = names.findIndex((name) => name.startsWith(options.get('sort')));
    if (first >= 0) sort(first);
    else draw();
  });
