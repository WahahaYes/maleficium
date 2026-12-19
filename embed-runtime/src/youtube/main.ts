// The YouTube runtime (`youtube@1`): the widget's thumbnail under a play
// button, and nothing loaded from YouTube before a click. The click asks the
// page to frame YouTube's player over the widget (`openPlayer`): a widget
// frame has no origin, so the player cannot run inside it. Option: `video`,
// the video id. The poster is a snapshot: the thumbnail with its play mark.
import {
  applyTheme,
  movePlayer,
  openPlayer,
  startBridge,
  status,
  type Init,
  type PlayerState,
  type Rect,
} from '../bridge';
import { plate } from '../kit/layout';

plate(document.body, { inset: false });

const thumb = document.getElementById('thumb') as HTMLImageElement;
const play = document.getElementById('play') as HTMLButtonElement;
const note = document.getElementById('msg') as HTMLElement;
const ID = /^[A-Za-z0-9_-]{11}$/;
let video = '';
let url: string | null = null;
let open = false;

function fail(message: string): void {
  play.hidden = true;
  note.hidden = false;
  note.textContent = message;
  status('error', message);
}

function whole(): Rect {
  const r = document.documentElement.getBoundingClientRect();
  return [0, 0, r.width, r.height];
}

play.addEventListener('click', () => openPlayer('youtube', video, whole()));
new ResizeObserver(() => {
  if (open) movePlayer(whole());
}).observe(document.documentElement);

function onPlayer(state: PlayerState): void {
  open = state === 'open';
  if (state === 'refused') {
    note.hidden = false;
    note.textContent = 'This video plays in the exported page.';
  }
}

function init(msg: Init): void {
  applyTheme(msg.theme);
  status('loading');
  const v = msg.options.video;
  if (typeof v !== 'string' || !ID.test(v)) {
    return fail('the youtube widget needs video=, the 11-character video id');
  }
  video = v;
  play.setAttribute('aria-label', msg.alt ? `Play video: ${msg.alt}` : 'Play video');
  const src = msg.sources.thumbnail;
  if (!src) return fail('the youtube widget has no thumbnail');
  if (url) URL.revokeObjectURL(url);
  url = URL.createObjectURL(new Blob([src.bytes], { type: src.mime || 'image/png' }));
  thumb.onload = () => {
    play.hidden = false;
    status('loaded');
  };
  thumb.onerror = () => fail('the thumbnail failed to load');
  thumb.src = url;
}

/**
 * The thumbnail with its play mark, as a PNG data URL: at least 640 px
 * wide, the mark sized as on a 640 px figure.
 */
function snapshot(): string | null {
  if (!thumb.naturalWidth || !thumb.naturalHeight) return null;
  const c = document.createElement('canvas');
  c.width = Math.max(thumb.naturalWidth, 640);
  c.height = Math.round((c.width * thumb.naturalHeight) / thumb.naturalWidth);
  const ctx = c.getContext('2d');
  if (!ctx) return null;
  ctx.drawImage(thumb, 0, 0, c.width, c.height);
  const s = c.width / 640;
  ctx.translate(c.width / 2 - 34 * s, c.height / 2 - 24 * s);
  ctx.scale(s, s);
  ctx.fillStyle = 'rgba(0, 0, 0, 0.72)';
  ctx.beginPath();
  ctx.roundRect(0, 0, 68, 48, 12);
  ctx.fill();
  ctx.fillStyle = '#fff';
  ctx.beginPath();
  ctx.moveTo(27, 14);
  ctx.lineTo(27, 34);
  ctx.lineTo(45, 24);
  ctx.closePath();
  ctx.fill();
  try {
    return c.toDataURL('image/png');
  } catch {
    return null;
  }
}

startBridge({ onInit: init, onTheme: applyTheme, onSnapshot: snapshot, onPlayer });
