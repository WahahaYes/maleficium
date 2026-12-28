const options = new URLSearchParams(location.hash.slice(1));
const video = document.querySelector('video');
const buttons = [...document.querySelectorAll('[data-time]')];

for (const button of buttons) {
  button.addEventListener('click', () => {
    video.currentTime = button.dataset.time;
  });
}

// Marks the part of the video that is showing.
video.addEventListener('timeupdate', () => {
  const now = buttons.findLast((button) => button.dataset.time <= video.currentTime + 0.05);
  for (const button of buttons) button.ariaPressed = button === now;
});

if (options.has('start')) video.currentTime = options.get('start');
