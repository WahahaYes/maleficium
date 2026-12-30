// @ts-check
// The page works without this script. It adds the colour mode, the live
// widgets, the page's own reload in the app, and helps for reading.
/** A mounted widget: its figure, box, frame and window. `over`: the page framed over it.
 *  @typedef {{fig: Element, box: HTMLElement, el: HTMLIFrameElement, win: Window, name: string,
 *    height: number, over?: HTMLIFrameElement}} Widget */
(function () {
  'use strict';
  const root = document.documentElement;
  const body = document.body;
  /** @param {string} css @param {ParentNode} [from] @returns {HTMLElement[]} */
  const all = (css, from = document) => Array.from(from.querySelectorAll(css));
  /** @template {keyof HTMLElementTagNameMap} K
   *  @param {K} tag @param {Partial<HTMLElementTagNameMap[K]>} props */
  const make = (tag, props) => Object.assign(document.createElement(tag), props);

  // ---- The colour mode: the host's `data-m-mode` on <html>, else the reader's own choice.
  const MODES = { system: 'Auto', light: 'Light', dark: 'Dark' };
  const MODE_KEY = 'mfw-reader-mode';
  const dark = window.matchMedia('(prefers-color-scheme: dark)');
  // The app's Article tab is such a host. It names the mode in the page's
  // address, and it is taken out at once: Back must not find an old one there.
  let tab = '';
  function readTab() {
    const named = /^#m-mode=(light|dark)/.exec(window.location.hash);
    if (!named) return;
    tab = named[0];
    window.history.replaceState(null, '', '#' + window.location.hash.slice(tab.length));
    root.setAttribute('data-m-mode', named[1]);
  }
  readTab();
  window.addEventListener('hashchange', readTab);
  const hostMode = () => root.getAttribute('data-m-mode') || '';
  const hosted = hostMode() in MODES;
  let choice = hostMode();
  try {
    if (!hosted) choice = window.localStorage.getItem(MODE_KEY) || '';
  } catch {
    // No storage in a sandboxed frame, nor on a page from disk in some browsers.
  }
  if (!(choice in MODES)) choice = 'system';
  const mode = () => (choice === 'system' ? (dark.matches ? 'dark' : 'light') : choice);
  function paint() {
    body.setAttribute('data-theme', mode());
    widgets.forEach(sendTheme);
  }
  dark.addEventListener('change', paint);
  /** @type {Widget[]} */
  const widgets = [];
  paint();
  if (hosted) {
    new MutationObserver(() => {
      if (!(hostMode() in MODES)) return;
      choice = hostMode();
      paint();
    }).observe(root, { attributeFilter: ['data-m-mode'] });
  } else {
    const button = make('button', { type: 'button', className: 'm-mode' });
    const label = () => {
      button.textContent = MODES[/** @type {keyof MODES} */ (choice)];
      button.title = button.ariaLabel = `Colour mode: ${button.textContent} (click to change)`;
    };
    label();
    button.addEventListener('click', () => {
      const names = Object.keys(MODES);
      choice = names[(names.indexOf(choice) + 1) % names.length];
      try {
        window.localStorage.setItem(MODE_KEY, choice);
      } catch {
        // The choice holds for this visit.
      }
      label();
      paint();
    });
    body.append(button);
  }

  // ---- Widgets. A figure shows its poster until it nears the screen of a
  // visible page; then its widget gets a frame, once.
  // A widget may never act as the page's site: no allow-same-origin.
  const SANDBOX =
    'allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads allow-forms allow-modals';
  const near = new IntersectionObserver(
    (entries) => {
      for (const e of entries)
        if (e.isIntersecting) {
          near.unobserve(e.target);
          mount(e.target);
        }
    },
    { rootMargin: '50% 0px' },
  );
  all('figure[data-widget]').forEach((fig) => near.observe(fig));
  /** @param {Element} fig */
  function mount(fig) {
    const box = /** @type {HTMLElement} */ (fig.querySelector('.frame'));
    const poster = fig.querySelector('.poster');
    const folder = (fig.getAttribute('data-folder') || '').split('/').map(encodeURIComponent);
    const options = fig.getAttribute('data-options');
    const name =
      poster?.getAttribute('alt') ||
      poster?.getAttribute('aria-label') ||
      fig.getAttribute('data-widget') ||
      '';
    const el = make('iframe', {
      title: name,
      allowFullscreen: true,
      referrerPolicy: 'no-referrer',
    });
    el.setAttribute('sandbox', SANDBOX + ' allow-pointer-lock');
    el.src = folder.join('/') + '/index.html' + (options ? '#' + options : '');
    // Under the poster, until the widget is there to see.
    box.prepend(el);
    const win = /** @type {Window} */ (el.contentWindow);
    /** @type {Widget} */
    const w = { fig, box, el, win, name, height: 0 };
    widgets.push(w);
    // A widget that leaves its page takes the page framed over it along.
    el.addEventListener('load', () => el.addEventListener('load', () => closeOver(w)), {
      once: true,
    });
  }
  window.addEventListener('message', (e) => {
    const d = e.data;
    const w = widgets.find((w) => w.win === e.source);
    if (!w || e.origin !== 'null' || d?.mfw !== 1) return;
    if (d.type === 'theme') sendTheme(w);
    else if (d.type === 'size') resize(w, d.height);
    else if (d.type === 'embed-open') openOver(w, d);
    else if (d.type === 'embed-move' && w.over && isRect(d.rect)) place(w.over, d.rect);
    else if (d.type === 'embed-close') closeOver(w);
  });
  /** @param {Widget} w @param {object} message */
  const tell = (w, message) => w.win.postMessage({ mfw: 1, ...message }, '*');
  /** @param {Widget} w */
  function sendTheme(w) {
    const style = getComputedStyle(body);
    const tokens = Object.fromEntries(
      __TOKENS__.map((name) => [name, style.getPropertyValue(name).trim()]),
    );
    tell(w, { type: 'theme', mode: mode(), tokens });
  }
  // The box follows the height the widget reports, between 120 px and the larger
  // of 960 px and two windows: a widget as high as its own frame would grow for
  // ever. The first report puts the figure live. 0, a page of only fixed
  // content, keeps the poster's shape.
  /** @param {Widget} w @param {unknown} height */
  function resize(w, height) {
    // The height of a widget that fills the screen says nothing of its figure.
    if (!Number.isFinite(height) || document.fullscreenElement === w.el) return;
    w.height = Number(height);
    w.fig.classList.add('live');
    fit(w);
  }
  /** @param {Widget} w */
  function fit(w) {
    if (w.height <= 0) return;
    const most = Math.max(960, window.innerHeight * 2);
    const border = w.box.offsetHeight - w.box.clientHeight;
    w.box.style.height = Math.min(Math.max(w.height, 120), most) + border + 'px';
    w.box.classList.add('sized');
  }
  window.addEventListener('resize', () => widgets.forEach(fit));

  // Some pages, video players among them, do not run without an origin, which a
  // widget cannot give them. So the reader frames one over the widget when asked,
  // at a rect in the widget's own pixels.
  /** @param {unknown} r @returns {r is number[]} */
  const isRect = (r) =>
    Array.isArray(r) && r.length === 4 && r.every(Number.isFinite) && r[2] > 0 && r[3] > 0;
  /** @param {HTMLElement} el @param {number[]} r */
  const place = (el, [left, top, width, height]) =>
    Object.assign(el.style, {
      left: left + 'px',
      top: top + 'px',
      width: width + 'px',
      height: height + 'px',
    });
  /** @param {Widget} w @param {{url?: unknown, rect?: unknown}} d */
  function openOver(w, { url, rect }) {
    const whole = typeof url === 'string' && /^https:\/\/./i.test(url);
    if (!whole || !isRect(rect)) {
      const why = whole
        ? 'the rect is not [x, y, width, height] with a size above 0'
        : 'the address is not a whole https:// address';
      const id = w.fig.getAttribute('data-widget');
      console.warn(`Maleficium: widget ${id}: embed-open refused: ${why}`);
      return tell(w, { type: 'embed', state: 'refused' });
    }
    w.over?.remove();
    const el = make('iframe', {
      className: 'm-over',
      title: w.name,
      allow: 'autoplay; encrypted-media; picture-in-picture; fullscreen',
      allowFullscreen: true,
      referrerPolicy: 'strict-origin-when-cross-origin',
    });
    el.setAttribute('sandbox', SANDBOX + ' allow-same-origin allow-presentation');
    el.src = url;
    place(el, rect);
    // The keyboard goes with a click in the widget, never from elsewhere.
    const clicked = document.activeElement === w.el;
    w.box.append(el);
    w.over = el;
    if (clicked) el.focus({ preventScroll: true });
    tell(w, { type: 'embed', state: 'open' });
  }
  /** @param {Widget} w */
  function closeOver(w) {
    if (!w.over) return;
    w.over.remove();
    w.over = undefined;
    tell(w, { type: 'embed', state: 'closed' });
  }

  // ---- Helps for reading.
  // Links out of the paper open in a new tab, so the reader keeps its place.
  for (const a of all('a[href^="http" i], a[href^="mailto:" i]'))
    Object.assign(a, { target: '_blank', rel: 'noopener noreferrer' });
  for (const e of all('.ltx_ERROR')) e.title ||= 'This did not convert (undefined or unsupported)';
  const article = document.querySelector('article') || body;
  /** A copy without ids and without what `drop` matches.
   *  @param {Element} el @param {string} drop */
  function copyOf(el, drop) {
    const copy = /** @type {Element} */ (el.cloneNode(true));
    all(drop, copy).forEach((x) => x.remove());
    all('[id]', copy).forEach((x) => x.removeAttribute('id'));
    return copy.childNodes;
  }

  // Footnotes move to a list after the text; each mark links to its entry.
  const list = make('ol', {});
  all('.ltx_role_footnote, .ltx_role_thanks', article).forEach((note, i) => {
    const content = note.querySelector('.ltx_note_content');
    if (!content) return;
    const id = 'm-note-' + (i + 1);
    const text = note.querySelector('.ltx_note_mark')?.textContent || String(i + 1);
    note.id ||= 'm-note-ref-' + (i + 1);
    const back = make('a', {
      href: '#' + note.id,
      textContent: '↩',
      ariaLabel: 'Back to the text',
    });
    const li = make('li', { id });
    li.style.listStyleType = `"${text}. "`;
    li.append(...copyOf(content, '.ltx_note_mark, .ltx_tag_note, .ltx_note_type'), back);
    list.append(li);
    const to = { href: '#' + id, textContent: text, ariaLabel: 'Footnote ' + text };
    note.replaceChildren(make('a', { className: 'm-note-ref', ...to }));
  });
  if (list.firstChild) {
    const notes = make('section', { id: 'm-notes', className: 'm-notes' });
    const title = { className: 'ltx_title ltx_title_section', textContent: 'Notes' };
    notes.append(make('h2', title), list);
    const bib = article.querySelector('.ltx_bibliography');
    if (bib) bib.before(notes);
    else article.append(notes);
    // The text of a second mark, of a note in the margin.
    all('.ltx_note_outer', article).forEach((x) => x.remove());
  }

  // A citation shows its entry in a card while the pointer or the focus is on it.
  // The card is in the citation, so the pointer may go into it.
  const card = make('span', { id: 'm-cite-card', className: 'm-cite-card', role: 'tooltip' });
  /** @param {Event} e */
  function cite(e) {
    const a = e.target instanceof Element ? e.target.closest('cite a[href^="#"]') : null;
    const entry =
      a && document.getElementById(decodeURIComponent(a.getAttribute('href') || '').slice(1));
    if (!a || !entry?.matches('.ltx_bibitem') || a.nextSibling === card) return;
    card.previousElementSibling?.removeAttribute('aria-describedby');
    card.replaceChildren(...copyOf(entry, '.ltx_bib_cited'));
    a.after(card);
    a.setAttribute('aria-describedby', card.id);
  }
  article.addEventListener('pointerover', cite);
  article.addEventListener('focusin', cite);
  document.addEventListener('keydown', (e) => e.key === 'Escape' && card.remove());

  // ---- The app's own page of a paper loads itself again after a compile. This is
  // here because the place is found by text, which the notes change.
  // A page without an origin may not fetch a file but may run a script beside
  // it: `version.js` names the page that is there now.
  const version = body.getAttribute('data-version');
  if (tab) document.querySelector('.m-pdf-link')?.remove();
  if (version) {
    /** @type {{mfwPage?: (there: string) => void}} */ (window).mfwPage = (there) => {
      if (there === version) return;
      // Its text would be part of the paragraph's.
      card.remove();
      const at = placeNow();
      window.location.replace((tab || (at && window.location.hash) || '#') + at);
      window.location.reload();
    };
    returnToPlace();
    setInterval(() => {
      if (document.hidden) return;
      const ask = make('script', { src: 'version.js?' + Date.now() });
      ask.onload = ask.onerror = () => ask.remove();
      document.head.append(ask);
    }, 1000);
  }
  // The reader's place goes over a reload in the address: the last paragraph or
  // figure that begins above the window's top, and how far above. It is found by
  // how it begins, as ids shift when a section goes in above; one that begins
  // like another is passed over.
  /** @param {(el: HTMLElement, start: string) => boolean} fits */
  function lastPlace(fits) {
    const els = all('main .ltx_para[id], main figure[id]');
    const starts = els.map((el) =>
      Array.from((el.textContent || '').replace(/[\d\s]+/g, ' '))
        .slice(0, 60)
        .join(''),
    );
    const i = els.findLastIndex(
      (el, i) => starts.indexOf(starts[i]) === starts.lastIndexOf(starts[i]) && fits(el, starts[i]),
    );
    return i < 0 ? null : { el: els[i], start: starts[i] };
  }
  function placeNow() {
    const at = lastPlace((el) => el.offsetHeight > 0 && el.getBoundingClientRect().top <= 0);
    if (!at) return '';
    const top = at.el.getBoundingClientRect().top;
    return '&m-place=' + [top, at.el.id, at.start].map(encodeURIComponent).join();
  }
  function returnToPlace() {
    const at = /^(#.*)&m-place=([^,]+),([^,]+),(.*)$/.exec(window.location.hash);
    if (!at) return;
    const setAddress = (/** @type {string} */ address) =>
      window.history.replaceState(null, '', address);
    // The anchor is back when the place is let go: WebKit goes to it, or for a bare
    // `#` to the top, once the page has loaded.
    setAddress(window.location.href.split('#')[0]);
    const [top, id, start] = at.slice(2).map(decodeURIComponent);
    const el = lastPlace((_, s) => s === start)?.el || document.getElementById(id);
    if (!el) return setAddress(at[1]);
    window.history.scrollRestoration = 'manual';
    const hold = () =>
      window.scrollBy({ top: el.getBoundingClientRect().top - Number(top), behavior: 'instant' });
    // The widgets take their heights after the load: hold on until they had
    // time to, or the reader moves.
    const sizes = new ResizeObserver(hold);
    sizes.observe(body);
    hold();
    const held = new AbortController();
    const letGo = () => {
      if (held.signal.aborted) return;
      held.abort();
      sizes.disconnect();
      // Not before: WebKit reads it once the page has loaded.
      window.history.scrollRestoration = 'auto';
      if (at[1] !== '#') setAddress(at[1]);
    };
    for (const move of ['wheel', 'touchstart', 'pointerdown', 'keydown'])
      window.addEventListener(move, letGo, { passive: true, signal: held.signal });
    setTimeout(letGo, 5000);
  }

  // The contents mark the section in view: the last heading above a line a
  // quarter down the screen.
  const entries = all('.m-contents a', article).flatMap((a) => {
    const to = document.getElementById(decodeURIComponent(a.getAttribute('href') || '').slice(1));
    return to ? [{ a, to: to.querySelector('h2, h3, h4, h5, h6') || to }] : [];
  });
  /** @type {HTMLElement | undefined} */
  let current;
  function spy() {
    const line = window.innerHeight / 4;
    const a = entries.findLast(({ to }) => to.getBoundingClientRect().top <= line)?.a;
    if (a === current) return;
    current?.removeAttribute('aria-current');
    current = a;
    a?.setAttribute('aria-current', 'location');
    const nav = a?.closest('nav');
    if (a && nav) nav.scrollTop = a.offsetTop - nav.clientHeight / 2;
  }
  // On a frame of its own: a layout in the handler stops WebKit from keeping the
  // text in view where it is when a widget above it grows.
  window.addEventListener('scroll', () => requestAnimationFrame(spy), { passive: true });
  window.addEventListener('resize', spy);
  spy();
})();
