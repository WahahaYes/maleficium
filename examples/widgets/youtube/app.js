const options = new URLSearchParams(location.hash.slice(1));
const player = document.getElementById('player');
const url =
  `https://www.youtube-nocookie.com/embed/${player.dataset.video}` +
  `?autoplay=1&start=${options.get('start') ?? 0}`;
let open = false;

// YouTube does not run inside a paper's frame, so the paper shows it over the thumbnail.
function ask(type) {
  const box = player.getBoundingClientRect();
  const rect = [box.x, box.y, box.width, box.height];
  parent.postMessage({ mfw: 1, type, url, rect }, '*');
}

player.addEventListener('click', () => {
  if (parent !== window) return ask('embed-open');
  // This page on its own: put the player in the thumbnail's place.
  const frame = document.createElement('iframe');
  frame.src = url;
  frame.title = 'Perpetual Ocean';
  frame.allow = 'autoplay; encrypted-media; picture-in-picture';
  frame.allowFullscreen = true;
  player.replaceWith(frame);
});

addEventListener('message', (event) => {
  if (event.data?.type === 'embed') open = event.data.state === 'open';
});
new ResizeObserver(() => {
  if (open) ask('embed-move');
}).observe(player);
