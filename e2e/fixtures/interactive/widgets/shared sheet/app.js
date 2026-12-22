// The figure's own option, a data file, and a drawing that follows the theme.
const options = new URLSearchParams(location.hash.slice(1));
document.getElementById('label').textContent = options.get('label');
fetch(document.getElementById('rows').href)
  .then((file) => file.text())
  .then((text) => {
    document.getElementById('read').textContent = text.trim().split('\n').join(' ');
  });
const pen = document.querySelector('canvas').getContext('2d');
function draw() {
  const root = getComputedStyle(document.documentElement);
  pen.fillStyle = root.getPropertyValue('--m-color-text') || '#222';
  pen.fillRect(0, 0, 40, 40);
}
draw();
addEventListener('message', (e) => {
  if (e.data?.type === 'theme') draw();
});
