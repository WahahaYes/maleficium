const options = new URLSearchParams(location.hash.slice(1));
document.querySelector('h1').textContent = options.get('title');
fetch(document.getElementById('scores').href)
  .then((file) => file.text())
  .then((text) => {
    const [beds, ...rows] = text
      .trim()
      .split('\n')
      .map((line) => line.split(','));
    const bed = beds.indexOf(options.get('bed'));
    const sum = rows.reduce((sum, row) => sum + Number(row[bed]), 0);
    document.getElementById('sum').textContent = `Sum: ${sum}`;
  });
addEventListener('message', (event) => {
  if (event.data?.type === 'embed') {
    document.getElementById('site').textContent += `${event.data.state}.`;
  }
});
