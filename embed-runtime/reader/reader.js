// @ts-check
/** @typedef {import('../schemas/types').BundleManifest} BundleManifest */
/** @typedef {import('../schemas/types').WidgetRecord} WidgetRecord */
/** @typedef {import('../schemas/types').AssetRecord} AssetRecord */
/** @typedef {import('../schemas/types').ColorMode} ColorMode */
/** @typedef {import('../schemas/types').BridgeInit} BridgeInit */
/** @typedef {import('../schemas/types').SourceMeta} SourceMeta */
/** @typedef {{light?: Record<string, string>, dark?: Record<string, string>}} TokenSets */
/** @typedef {TokenSets & {plates?: Record<string, TokenSets & {mode: ColorMode}>}} ThemeIsland */
/** A mounted widget's frame.
 *  `folder`: a folder widget's, not a runtime's. `over`: the page or player
 *  framed over it.
 *  @typedef {{id: string, fig: Element, win: Window, folder: boolean, started: boolean,
 *    over?: HTMLIFrameElement | null, height?: number, sizing?: boolean,
 *    applied?: number}} Frame */
(function () {
  'use strict';
  var FOLDER = __FOLDER__;
  var body = document.body;
  // A missing or malformed island reads as empty: the page then shows its
  // posters, it never throws.
  /** @param {string} id @returns {object} */
  function island(id) {
    var el = document.getElementById(id);
    if (!el) return {};
    try {
      var v = JSON.parse(el.textContent || '');
      return v && typeof v === 'object' ? v : {};
    } catch (_) {
      return {};
    }
  }
  // The app's Article tab, where a widget reaches no network.
  var offline = body.hasAttribute('data-offline');
  // What a widget's frame may do: never act as the page's site
  // (allow-same-origin).
  var SANDBOX =
    'allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads allow-forms allow-modals';
  var manifest = /** @type {Partial<BundleManifest>} */ (island('mfw-manifest'));
  // The single-file widget documents are read on the first mount, not at
  // load: a page whose widgets stay off screen never parses them.
  /** @type {Record<string, unknown> | null} */
  var docs = null;
  // The kit modules a bundle stores once (a single file's island), read at
  // the first mount of a widget that runs some.
  /** @type {Record<string, unknown> | null} */
  var kitSources = null;
  var blobs = /** @type {Record<string, string>} */ (island('mfw-assets'));
  // The paper's theme record, the one the page's CSS was written from:
  // every widget gets the same values the chrome is styled with.
  var themes = /** @type {ThemeIsland} */ (island('mfw-theme'));
  var dark = window.matchMedia('(prefers-color-scheme: dark)');
  // The colour mode is the reader's choice, kept in this browser: system
  // (prefers-color-scheme), light or dark. A host page with a control of
  // its own sets `data-m-mode` on <html> before the reader starts, and an
  // app framing the page sends an `article-mode` message; either way the
  // page's toggle steps aside and nothing is stored (see below).
  var MODES = ['system', 'light', 'dark'];
  var MODE_KEY = 'mfw-reader-mode';
  var HOST_MODE = 'data-m-mode';
  var root = document.documentElement;
  var hostMode = root.getAttribute(HOST_MODE) || '';
  var hosted = MODES.indexOf(hostMode) >= 0;
  var choice = 'system';
  if (hosted) {
    choice = hostMode;
  } else {
    try {
      var saved = window.localStorage.getItem(MODE_KEY) || '';
      if (MODES.indexOf(saved) >= 0) choice = saved;
    } catch (_) {
      // No storage (a sandboxed frame, a file:// page in some browsers).
    }
  }
  /** @returns {ColorMode} */
  function mode() {
    if (choice === 'light' || choice === 'dark') return choice;
    return dark.matches ? 'dark' : 'light';
  }
  function paint() {
    body.setAttribute('data-theme', mode());
  }
  paint();
  // A widget with its own plate (`plate=`) keeps its theme in both modes.
  var plates = themes.plates || {};
  /** @param {string} id @returns {BridgeInit['theme']} */
  function theme(id) {
    var own = plates[id];
    if (own) return { mode: own.mode, tokens: own[own.mode] || {} };
    var m = mode();
    return { mode: m, tokens: themes[m] || {} };
  }
  /** @param {string} s */
  function b64(s) {
    var bin = atob(s),
      out = new Uint8Array(bin.length);
    for (var i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  }

  /** @type {Record<string, WidgetRecord>} */
  var widgets = {};
  (Array.isArray(manifest.widgets) ? manifest.widgets : []).forEach(function (w) {
    if (w && typeof w.id === 'string') widgets[w.id] = w;
  });
  /** @type {Frame[]} */
  var frames = [];
  // A widget that fails gives its place back to the poster: the frame is
  // hidden again and the caption says so. A figure goes live only when its
  // widget reports painted (`status loaded`): until then the poster covers
  // the frame, so a screenshot never catches a mounted-but-blank widget.
  /** @param {Element} fig */
  function fail(fig) {
    frames.forEach(function (r) {
      if (r.fig === fig) closeOver(r);
    });
    fig.classList.remove('live');
    fig.setAttribute('data-state', 'error');
    // The poster comes back at its own shape.
    var frame = fig.querySelector('.frame');
    if (frame instanceof HTMLElement) {
      frame.classList.remove('sized');
      frame.style.height = '';
    }
  }
  /** @param {string} key @returns {Promise<ArrayBuffer>} */
  function bytesOf(key) {
    var a = (manifest.assets || {})[key];
    if (!a) return Promise.reject(new Error('no asset ' + key));
    if (a.mode === 'inline') return Promise.resolve(b64(blobs[a.sha256] || '').buffer);
    if (a.mode !== 'bundled') return Promise.reject(new Error('remote asset ' + key));
    var path = a.path;
    return fetch(path).then(function (r) {
      if (!r.ok) throw new Error(path + ': ' + r.status);
      return r.arrayBuffer();
    });
  }
  /** @param {AssetRecord} a @param {string} role */
  function nameOf(a, role) {
    var s = a.source || (a.mode === 'bundled' ? a.path : '') || role;
    return s.split('/').pop() || role;
  }
  /** @param {Frame} rec */
  function init(rec) {
    var w = widgets[rec.id],
      assets = manifest.assets || {},
      roles = Object.keys(w.sources || {});
    var remote = roles.some(function (r) {
      return assets[w.sources[r]].mode === 'remote';
    });
    if (remote) {
      rec.fig.setAttribute('data-state', 'poster-only');
      return;
    }
    Promise.all(
      roles.map(function (r) {
        return bytesOf(w.sources[r]);
      }),
    )
      .then(function (bufs) {
        /** @type {Record<string, SourceMeta & {bytes: ArrayBuffer}>} */
        var sources = {};
        roles.forEach(function (r, i) {
          var a = assets[w.sources[r]];
          sources[r] = { name: nameOf(a, r), mime: a.mime, sha256: a.sha256, bytes: bufs[i] };
        });
        /** @type {BridgeInit & {mfw: 1}} */
        var msg = {
          mfw: 1,
          type: 'init',
          protocol: 1,
          widgetId: w.id,
          runtime: w.runtime || '',
          alt: w.alt || '',
          options: w.options || {},
          theme: theme(rec.id),
          sources: sources,
        };
        rec.win.postMessage(msg, '*', bufs);
        rec.fig.setAttribute('data-state', 'loading');
      })
      .catch(function () {
        fail(rec.fig);
      });
  }
  window.addEventListener('message', function (e) {
    var d = e.data;
    if (e.origin !== 'null' || !d || d.mfw !== 1) return;
    for (var i = 0; i < frames.length; i++) {
      if (frames[i].win !== e.source) continue;
      if (frames[i].folder) heard(frames[i], d);
      else if (d.type === 'ready' && !frames[i].started) {
        frames[i].started = true;
        try {
          init(frames[i]);
        } catch (_) {
          fail(frames[i].fig);
        }
      } else if (d.type === 'status' && d.state === 'loaded') {
        var fig = frames[i].fig;
        if (fig.getAttribute('data-state') === 'error') return;
        if (!fig.classList.contains('live')) {
          fig.classList.add('live');
          applySize(frames[i]);
        }
        fig.setAttribute('data-state', 'ready');
      } else if (d.type === 'status' && d.state === 'error') fail(frames[i].fig);
      else if (d.type === 'size') size(frames[i], d.height);
      else if (d.type === 'player-open') openPlayer(frames[i], d);
      else if (d.type === 'player-move') moveOver(frames[i], d.rect);
      else if (d.type === 'player-close') closeOver(frames[i]);
      return;
    }
  });
  // What a folder widget says: its frame script asks for the theme, reports
  // the height and, in the Article tab, an address the page's policy kept it
  // from; the author's own script asks for an embedded page.
  /** @param {Frame} rec @param {{type?: unknown, height?: unknown, address?: unknown, url?: unknown, rect?: unknown}} d */
  function heard(rec, d) {
    if (d.type === 'theme') sendTheme(rec);
    else if (d.type === 'size') size(rec, d.height);
    else if (d.type === 'embed-open') openEmbed(rec, d);
    else if (d.type === 'embed-move') moveOver(rec, d.rect);
    else if (d.type === 'embed-close') closeOver(rec);
    else if (d.type === 'blocked' && offline) blocked(rec, addressOf(d.address));
  }
  // The tokens a folder widget gets, as the page itself computes them.
  var TOKENS = Object.keys(themes.light || {}).filter(function (name) {
    return /^--m-(color-|font-|size-base$|radius$)/.test(name);
  });
  /** @param {Frame} rec */
  function sendTheme(rec) {
    var style = getComputedStyle(body);
    /** @type {Record<string, string>} */
    var tokens = {};
    TOKENS.forEach(function (name) {
      tokens[name] = style.getPropertyValue(name).trim();
    });
    rec.win.postMessage({ mfw: 1, type: 'theme', mode: mode(), tokens: tokens }, '*');
  }
  /** @param {unknown} s @returns {URL | null} */
  function addressOf(s) {
    try {
      return typeof s === 'string' ? new URL(s) : null;
    } catch (_) {
      return null;
    }
  }
  /** @param {Frame} rec @param {URL | null} address */
  function blocked(rec, address) {
    if (address && /^(http|ws)s?:$/.test(address.protocol))
      note(rec.fig, 'Loads from ' + address.host + '. It works in the exported page.');
  }
  // Pages a widget has the reader frame over it. A widget's frame has no
  // origin, and some pages, video players among them, do not run without
  // one. The widget asks with a message, giving the rect in its own pixels;
  // `-move` places the page again and `-close` removes it. One per widget.
  // A folder widget may open any https: page of another site (`embed-open
  // {url, rect}`) and is answered `embed {state}`: `open`, `closed` or
  // `refused`, with the reason in the console. A runtime opens a player of a
  // provider it declares (capabilities.players), with `player-open`, and is
  // answered `player`.
  /** @type {Record<string, {id: RegExp, url: string}>} */
  var PLAYERS = {
    youtube: {
      id: /^[A-Za-z0-9_-]{11}$/,
      url: 'https://www.youtube-nocookie.com/embed/{id}?autoplay=1&rel=0',
    },
    vimeo: { id: /^[0-9]{1,12}$/, url: 'https://player.vimeo.com/video/{id}?autoplay=1&dnt=1' },
  };
  /** @param {Frame} rec @param {string} state */
  function tell(rec, state) {
    var type = rec.folder ? 'embed' : 'player';
    rec.win.postMessage({ mfw: 1, type: type, state: state }, '*');
  }
  /** @param {unknown} r @returns {number[] | null} */
  function rectOf(r) {
    if (!Array.isArray(r) || r.length !== 4) return null;
    for (var i = 0; i < 4; i++) if (typeof r[i] !== 'number' || !isFinite(r[i])) return null;
    return r[2] > 0 && r[3] > 0 ? r : null;
  }
  /** @param {HTMLElement} f @param {number[]} r */
  function place(f, r) {
    f.style.left = r[0] + 'px';
    f.style.top = r[1] + 'px';
    f.style.width = r[2] + 'px';
    f.style.height = r[3] + 'px';
  }
  /** @param {Frame} rec @param {{url?: unknown, rect?: unknown}} d */
  function openEmbed(rec, d) {
    var url = addressOf(d.url);
    var r = rectOf(d.rect);
    /** @param {string} why */
    function refuse(why) {
      console.warn('Maleficium: widget ' + rec.id + ': embed-open refused: ' + why);
      tell(rec, 'refused');
    }
    if (!url || url.protocol !== 'https:')
      return refuse('the address is not a whole https:// address');
    if (!r) return refuse('the rect is not [x, y, width, height] with a size above 0');
    if (offline) {
      blocked(rec, url);
      tell(rec, 'refused');
      return;
    }
    // No page of this site: the reader is the frame's parent, so the site's
    // own protection against framing (X-Frame-Options: SAMEORIGIN,
    // frame-ancestors 'self') lets it in with the reader's cookies, cropped
    // as the widget likes. Whatever its port, and with or without the dot that
    // ends a full host name. A page opened from disk has no site to compare.
    var site = addressOf(self.origin);
    if (site && url.hostname.replace(/\.$/, '') === site.hostname.replace(/\.$/, ''))
      return refuse("it is a page of this paper's own site");
    var f = openOver(rec, url.href, SANDBOX + ' allow-same-origin allow-presentation', r);
    // An address elsewhere may lead back here, to a page that need not finish
    // loading. Only one of this very origin can be read, and it goes. WebKit
    // can also read another site's about:blank, with a fragment or without.
    var watch = setInterval(function () {
      if (rec.over !== f) clearInterval(watch);
      else if (f.contentDocument && !/^about:blank/.test(f.contentDocument.URL)) {
        closeOver(rec, true);
        refuse("the page led back to this paper's own site");
      }
    }, 50);
  }
  /** @param {Frame} rec @param {{provider?: unknown, video?: unknown, rect?: unknown}} d */
  function openPlayer(rec, d) {
    var w = widgets[rec.id];
    var listed = w && (manifest.runtimes || {})[w.runtime || ''];
    var rt = (listed && listed.capabilities) || {};
    var provider = typeof d.provider === 'string' ? d.provider : '';
    var p = Object.prototype.hasOwnProperty.call(PLAYERS, provider) ? PLAYERS[provider] : null;
    var r = rectOf(d.rect);
    /** @param {string} x */
    var asked = function (x) {
      return x === provider;
    };
    if (
      !w ||
      !p ||
      !r ||
      typeof d.video !== 'string' ||
      !p.id.test(d.video) ||
      !(rt.players || []).some(asked) ||
      !(manifest.players || []).some(asked) ||
      !rec.fig.classList.contains('live')
    ) {
      tell(rec, 'refused');
      return;
    }
    openOver(
      rec,
      p.url.replace('{id}', d.video),
      'allow-scripts allow-same-origin allow-popups allow-presentation',
      r,
    );
  }
  /** @param {Frame} rec @param {string} url @param {string} sandbox @param {number[]} r */
  function openOver(rec, url, sandbox, r) {
    closeOver(rec, true);
    var f = document.createElement('iframe');
    f.className = 'm-over';
    f.setAttribute('title', widgets[rec.id].alt || 'Video');
    f.setAttribute('sandbox', sandbox);
    f.setAttribute('allow', 'autoplay; encrypted-media; picture-in-picture; fullscreen');
    f.setAttribute('allowfullscreen', '');
    f.setAttribute('referrerpolicy', 'strict-origin-when-cross-origin');
    f.src = url;
    place(f, r);
    // The keyboard goes with a click in the widget, never from elsewhere.
    var clicked = rec.fig.contains(document.activeElement);
    var frame = rec.fig.querySelector('.frame');
    if (frame) frame.appendChild(f);
    rec.over = f;
    if (clicked) f.focus({ preventScroll: true });
    tell(rec, 'open');
    return f;
  }
  /** @param {Frame} rec @param {unknown} rect */
  function moveOver(rec, rect) {
    var r = rectOf(rect);
    if (rec.over && r) place(rec.over, r);
  }
  /** @param {Frame} rec @param {boolean} [quiet] */
  function closeOver(rec, quiet) {
    if (!rec.over) return;
    rec.over.remove();
    rec.over = null;
    if (!quiet) tell(rec, 'closed');
  }
  // The widget owns its height: it reports its content's (`size`, which
  // every exported widget document sends), and the frame follows, held
  // between SIZE_MIN and the larger of SIZE_CAP and twice the window's
  // height. The cap only stops a runaway (a widget sized from its own
  // frame's height grows until it): a phone-length widget is taller than
  // the window and the page scrolls past it, never a scroll box inside the
  // page. Changes under 2 px are dropped and at most one is applied per
  // animation frame.
  var SIZE_MIN = 120,
    SIZE_CAP = 960;
  // Reports are held until the figure is live: until then the poster
  // covers the frame at the poster's shape, and a widget reads that shape
  // while it starts (its loading text would otherwise shrink the frame
  // under it first). A folder widget's first report comes once its page has
  // loaded with its theme on, and puts the figure live; a height of 0, a page
  // of only fixed content, keeps the poster's shape.
  /** @param {Frame} rec @param {unknown} h */
  function size(rec, h) {
    if (typeof h !== 'number' || !isFinite(h) || h < 0) return;
    rec.height = h;
    if (rec.folder && !rec.fig.classList.contains('live')) {
      rec.fig.classList.add('live');
      rec.fig.setAttribute('data-state', 'ready');
      applySize(rec);
      return;
    }
    if (rec.sizing || !rec.fig.classList.contains('live')) return;
    rec.sizing = true;
    requestAnimationFrame(function () {
      rec.sizing = false;
      applySize(rec);
    });
  }
  /** @param {Frame} rec */
  function applySize(rec) {
    var frame = rec.fig.querySelector('.frame');
    if (!rec.height || !rec.fig.classList.contains('live') || !(frame instanceof HTMLElement))
      return;
    var cap = Math.max(SIZE_CAP, window.innerHeight * 2);
    var h = Math.min(Math.max(Math.ceil(rec.height), SIZE_MIN), cap);
    // The frame is border-box: its borders sit outside the widget's height.
    var edge = frame.offsetHeight - frame.clientHeight;
    var want = h + edge;
    if (rec.applied && Math.abs(rec.applied - want) < 2) return;
    rec.applied = want;
    frame.style.height = want + 'px';
    frame.classList.add('sized');
  }
  window.addEventListener('resize', function () {
    frames.forEach(applySize);
  });
  function applyMode() {
    paint();
    frames.forEach(function (f) {
      if (f.folder) sendTheme(f);
      if (!f.started) return;
      var t = theme(f.id);
      f.win.postMessage({ mfw: 1, type: 'theme', mode: t.mode, tokens: t.tokens }, '*');
    });
  }
  dark.addEventListener('change', function () {
    if (choice === 'system') applyMode();
  });
  // The page's own toggle: Auto -> Light -> Dark.
  /** @type {Record<string, string>} */
  var NAMES = { system: 'Auto', light: 'Light', dark: 'Dark' };
  var toggle = document.createElement('button');
  toggle.type = 'button';
  toggle.className = 'm-mode';
  function label() {
    toggle.textContent = NAMES[choice];
    toggle.title = 'Colour mode: ' + NAMES[choice] + ' (click to change)';
    toggle.setAttribute('aria-label', toggle.title);
  }
  label();
  toggle.addEventListener('click', function () {
    choice = MODES[(MODES.indexOf(choice) + 1) % MODES.length];
    try {
      window.localStorage.setItem(MODE_KEY, choice);
    } catch (_) {
      // Not kept; the choice holds for this visit.
    }
    label();
    applyMode();
  });
  toggle.hidden = hosted;
  body.appendChild(toggle);
  // The host page's own control: follow its attribute as it changes.
  if (hosted)
    new MutationObserver(function () {
      var m = root.getAttribute(HOST_MODE) || '';
      if (MODES.indexOf(m) < 0 || m === choice) return;
      choice = m;
      applyMode();
    }).observe(root, { attributes: true, attributeFilter: [HOST_MODE] });
  // An embedding app (the in-app Article tab) sets the mode itself; only
  // the parent is heard, and its choice is not stored here.
  window.addEventListener('message', function (e) {
    var d = e.data;
    if (parent === window || e.source !== parent || !d || d.mfw !== 1) return;
    if (d.type !== 'article-mode' || MODES.indexOf(d.mode) < 0) return;
    toggle.hidden = true;
    if (d.mode === choice) return;
    choice = d.mode;
    applyMode();
  });
  // A widget this copy cannot run keeps its poster and says why: no record,
  // a fallback, a runtime the manifest does not list, or no document to
  // mount.
  /** @param {Element} fig @param {WidgetRecord | undefined} w */
  function posterOnly(fig, w) {
    fig.setAttribute('data-state', 'poster-only');
    var name = (w && (w.runtime || w.type)) || fig.getAttribute('data-type') || 'unknown';
    note(
      fig,
      'Interactive version unavailable: this reader does not know runtime ' + String(name) + '.',
    );
  }
  // One line under a figure, its first.
  /** @param {Element} fig @param {string} text */
  function note(fig, text) {
    if (fig.querySelector('.m-widget-note')) return;
    var p = document.createElement('p');
    p.className = 'm-widget-note';
    p.textContent = text;
    fig.appendChild(p);
  }
  // A folder widget runs as it is; any other needs its runtime in the manifest.
  /** @param {WidgetRecord | undefined} w @returns {w is WidgetRecord} */
  function runnable(w) {
    if (!w || w.fallback) return false;
    return (
      !!w.folder || Object.prototype.hasOwnProperty.call(manifest.runtimes || {}, w.runtime || '')
    );
  }
  // One of a single file's widget documents: a runtime's by the widget's id,
  // a folder's by its page's path.
  /** @param {string} key @returns {string | null} */
  function carried(key) {
    var all = docs || (docs = /** @type {Record<string, unknown>} */ (island('mfw-widgets')));
    var doc = all[key];
    return typeof doc === 'string' ? doc : null;
  }
  // The address of a folder's page, one for every figure that shows it: the
  // bundle's own file, or a blob of a single file's document.
  /** @type {Record<string, string>} */
  var pages = {};
  /** @param {string} folder @returns {string | null} */
  function pageOf(folder) {
    var path = folder + '/index.html';
    if (FOLDER) return path.split('/').map(encodeURIComponent).join('/');
    if (!pages[path]) {
      var doc = carried(path);
      if (doc === null) return null;
      pages[path] = URL.createObjectURL(new Blob([doc], { type: 'text/html' }));
    }
    return pages[path];
  }
  // The document a runtime's frame gets: the folded document of a
  // single-file bundle (null when it carries none), or the folder's own
  // file. Read only here, at mount.
  /** @param {WidgetRecord} w @returns {string | null} */
  function documentOf(w) {
    return FOLDER ? w.entry || null : carried(w.id);
  }
  // The kit modules a widget runs, in the order they are spliced in
  // (dependencies first).
  /** @param {WidgetRecord} w @returns {string[]} */
  function kitOf(w) {
    return Array.isArray(w.kit) ? w.kit : [];
  }
  // `doc` with one inline classic script per module source ahead of its
  // first script, so the widget's own scripts find `mkit.<name>`.
  /** @param {string} doc @param {string[]} scripts */
  function splice(doc, scripts) {
    var tags = scripts
      .map(function (src) {
        return '<script>' + src + '<\/script>';
      })
      .join('');
    var at = doc.search(/<script[\s>]/i);
    return at < 0 ? doc + tags : doc.slice(0, at) + tags + doc.slice(at);
  }
  /** @param {string} url @returns {Promise<string>} */
  function text(url) {
    return fetch(url).then(function (r) {
      if (!r.ok) throw new Error(url + ': ' + r.status);
      return r.text();
    });
  }
  // The document with the widget's kit modules in it, to `done`; `missing`
  // when the bundle lacks one. A single file reads them from its island, a
  // folder fetches its own files, as it does an asset.
  /** @param {WidgetRecord} w @param {string[]} names @param {(doc: string) => void} done
   *  @param {() => void} missing */
  function withKit(w, names, done, missing) {
    var record = (manifest.kit && manifest.kit.modules) || {};
    if (!FOLDER) {
      var all =
        kitSources || (kitSources = /** @type {Record<string, unknown>} */ (island('mfw-kit')));
      var doc = documentOf(w);
      /** @type {string[]} */
      var scripts = [];
      names.forEach(function (n) {
        var s = all[n];
        if (typeof s === 'string') scripts.push(s);
      });
      if (doc === null || scripts.length !== names.length) missing();
      else done(splice(doc, scripts));
      return;
    }
    var urls = [w.entry].concat(
      names.map(function (n) {
        return record[n] && record[n].path;
      }),
    );
    if (
      !urls.every(
        /** @param {unknown} u @returns {u is string} */ function (u) {
          return typeof u === 'string';
        },
      )
    ) {
      missing();
      return;
    }
    Promise.all(urls.map(text)).then(function (parts) {
      done(splice(parts[0], parts.slice(1)));
    }, missing);
  }
  // Widgets mount lazily: each figure shows its poster until it comes near
  // the screen (half a screen ahead) while the page is visible, and only
  // then gets its frame and its runtime. Once mounted a widget stays
  // mounted.
  /** @typedef {{fig: Element, w: WidgetRecord, near: boolean}} Waiting */
  /** @type {Waiting[]} */
  var waiting = [];
  /** @param {Waiting} item */
  function start(item) {
    var i = waiting.indexOf(item);
    if (i < 0) return;
    waiting.splice(i, 1);
    if (io) io.unobserve(item.fig);
    try {
      mount(item.fig, item.w);
    } catch (_) {
      try {
        posterOnly(item.fig, item.w);
      } catch (_e) {
        /* the poster stays as it is */
      }
    }
  }
  function flush() {
    if (document.visibilityState === 'hidden') return;
    waiting
      .filter(function (item) {
        return item.near || !io;
      })
      .forEach(start);
  }
  var io =
    typeof IntersectionObserver === 'function'
      ? new IntersectionObserver(
          function (entries) {
            entries.forEach(function (e) {
              for (var i = 0; i < waiting.length; i++) {
                if (waiting[i].fig === e.target) waiting[i].near = e.isIntersecting;
              }
            });
            flush();
          },
          { rootMargin: '50% 0px' },
        )
      : null;
  document.addEventListener('visibilitychange', flush);
  Array.prototype.forEach.call(document.querySelectorAll('figure[data-widget]'), function (fig) {
    var w = widgets[fig.getAttribute('data-widget')];
    try {
      if (!runnable(w)) {
        posterOnly(fig, w);
        return;
      }
      fig.setAttribute('data-state', 'deferred');
      var item = { fig: fig, w: w, near: false };
      waiting.push(item);
      if (io) io.observe(fig);
    } catch (_) {
      try {
        posterOnly(fig, w);
      } catch (_e) {
        /* the poster stays as it is */
      }
    }
  });
  flush();
  /** @param {Element} fig @param {WidgetRecord} w */
  function mount(fig, w) {
    if (w.folder) {
      var page = pageOf(w.folder);
      mountFrame(fig, w, page && page + (w.fragment ? '#' + w.fragment : ''), false);
      return;
    }
    var names = kitOf(w);
    if (names.length === 0) {
      mountFrame(fig, w, documentOf(w), false);
      return;
    }
    withKit(
      w,
      names,
      function (doc) {
        try {
          mountFrame(fig, w, doc, true);
        } catch (_) {
          fail(fig);
        }
      },
      function () {
        posterOnly(fig, w);
      },
    );
  }
  // Mounts the frame. `doc` is the address of a folder's page or of a folder
  // bundle's file, or the frame's own text.
  /** @param {Element} fig @param {WidgetRecord} w @param {string | null} doc @param {boolean} spliced */
  function mountFrame(fig, w, doc, spliced) {
    var frame = fig.querySelector('.frame');
    if (doc === null || !frame) {
      posterOnly(fig, w);
      return;
    }
    fig.removeAttribute('data-state');
    var f = document.createElement('iframe');
    f.setAttribute('sandbox', SANDBOX);
    f.setAttribute('title', w.alt || w.id);
    f.setAttribute('referrerpolicy', 'no-referrer');
    if (w.folder || (FOLDER && !spliced)) f.src = doc;
    else f.srcdoc = doc;
    frame.appendChild(f);
    if (!f.contentWindow) return;
    /** @type {Frame} */
    var rec = {
      id: w.id,
      fig: fig,
      win: f.contentWindow,
      folder: !!w.folder,
      started: false,
    };
    frames.push(rec);
    // A widget that leaves its page takes the page framed over it along.
    var loads = 0;
    f.addEventListener('load', function () {
      if (loads++) closeOver(rec);
    });
  }
})();

// An embedding app (the in-app Article tab) hears where each figure
// settled: its widget painted, failed or keeps its poster. Each state is
// told once per figure; a page that is not framed tells nothing.
(function () {
  'use strict';
  if (window.parent === window) return;
  var SETTLED = ['ready', 'error', 'poster-only'];
  /** @type {Record<string, string>} */
  var told = {};
  /** @param {Node} fig */
  function tell(fig) {
    if (!(fig instanceof Element)) return;
    var id = fig.getAttribute('data-widget');
    var state = fig.getAttribute('data-state');
    if (!id || !state || SETTLED.indexOf(state) < 0) return;
    if (told[id] === state) return;
    told[id] = state;
    try {
      parent.postMessage({ mfw: 1, type: 'article-widget', widgetId: id, state: state }, '*');
    } catch (_) {
      /* no app listening */
    }
  }
  var figs = document.querySelectorAll('figure[data-widget]');
  Array.prototype.forEach.call(figs, tell);
  if (typeof MutationObserver !== 'function') return;
  var watch = new MutationObserver(function (records) {
    records.forEach(function (r) {
      tell(r.target);
    });
  });
  Array.prototype.forEach.call(figs, function (fig) {
    watch.observe(fig, { attributes: true, attributeFilter: ['data-state'] });
  });
})();

// The article's own niceties. Everything here is optional: with scripts off
// the article still reads, so nothing below is needed to read it.
(function () {
  'use strict';
  // Its own manifest read: the widget IIFE above owns its `manifest`, and
  // sharing across the scopes reads as a ReferenceError that kills every
  // nicety below on a multi-section page.
  /** @param {string} id @returns {object} */
  function island(id) {
    var el = document.getElementById(id);
    if (!el) return {};
    try {
      var v = JSON.parse(el.textContent || '');
      return v && typeof v === 'object' ? v : {};
    } catch (_) {
      return {};
    }
  }
  var manifest = /** @type {Partial<BundleManifest>} */ (island('mfw-manifest'));
  // acmart's Creative Commons licence converts to a bare "© cc" line and a
  // note holding only the type ("by", "by-sa", ...): show it as the licence
  // it names (acmart's default version, 4.0).
  (function () {
    var note = document.querySelector('.ltx_note.ltx_role_cc-license .ltx_note_content');
    var dates = document.querySelector('.ltx_dates');
    if (!note || !dates || !/^\s*©\s*cc\s*$/i.test(dates.textContent)) return;
    var type = ((note.lastChild && note.lastChild.textContent) || '').trim().toLowerCase();
    if (!/^by(-nc)?(-sa|-nd)?$/.test(type)) return;
    var a = document.createElement('a');
    a.className = 'm-license';
    a.setAttribute('href', 'https://creativecommons.org/licenses/' + type + '/4.0/');
    a.textContent = 'CC ' + type.toUpperCase() + ' 4.0';
    dates.textContent = '';
    dates.appendChild(a);
  })();
  // Links out of the paper open in a new tab, so the reader keeps its place.
  Array.prototype.forEach.call(document.querySelectorAll('a[href]'), function (a) {
    if (/^(https?|mailto):/i.test(a.getAttribute('href') || '')) {
      a.setAttribute('target', '_blank');
      a.setAttribute('rel', 'noopener noreferrer');
    }
  });
  var main = document.querySelector('main');
  var found = document.querySelector('article') || main;
  if (!main || !found) return;
  var article = found;
  /** @template {keyof HTMLElementTagNameMap} K
   *  @param {K} tag @param {string | null} [cls] @param {string | null} [text] */
  function el(tag, cls, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text) e.textContent = text;
    return e;
  }

  // A missing figure is a visible placeholder, not a broken image.
  Array.prototype.forEach.call(article.querySelectorAll('img.ltx_missing_image'), function (img) {
    var name = img.getAttribute('data-graphic') || img.getAttribute('alt') || 'figure';
    var box = el('div', 'm-missing', 'Missing figure: ' + name);
    box.setAttribute('role', 'img');
    box.setAttribute('aria-label', 'Missing figure ' + name);
    if (img.parentNode) img.parentNode.replaceChild(box, img);
  });
  Array.prototype.forEach.call(article.querySelectorAll('.ltx_ERROR'), function (e) {
    if (!e.title) e.title = 'This did not convert (undefined or unsupported)';
  });

  // Footnotes move to a list after the text; the mark links to its entry.
  var notes = article.querySelectorAll('.ltx_note.ltx_role_footnote');
  if (notes.length) {
    var sec = el('section', 'm-notes');
    sec.id = 'm-notes';
    sec.appendChild(el('h2', 'ltx_title ltx_title_section', 'Notes'));
    var list = el('ol');
    Array.prototype.forEach.call(notes, function (note, i) {
      var content = note.querySelector('.ltx_note_content');
      if (!content) return;
      var n = i + 1;
      if (!note.id) note.id = 'm-note-ref-' + n;
      var li = el('li');
      li.id = 'm-note-' + n;
      var copy = /** @type {Element} */ (content.cloneNode(true));
      Array.prototype.forEach.call(
        copy.querySelectorAll('.ltx_note_mark, .ltx_tag_note, [id]'),
        function (x) {
          if (x.id) x.removeAttribute('id');
          else if (x.parentNode) x.parentNode.removeChild(x);
        },
      );
      while (copy.firstChild) li.appendChild(copy.firstChild);
      var back = el('a', null, '↩');
      back.href = '#' + note.id;
      back.setAttribute('aria-label', 'Back to the text');
      li.appendChild(back);
      list.appendChild(li);
      var mark = note.querySelector('.ltx_note_mark');
      if (mark) {
        var a = el('a', 'm-note-ref', mark.textContent);
        a.href = '#m-note-' + n;
        a.setAttribute('aria-label', 'Footnote ' + n);
        if (mark.parentNode) mark.parentNode.replaceChild(a, mark);
      }
    });
    sec.appendChild(list);
    var bib = article.querySelector('.ltx_bibliography');
    if (bib && bib.parentNode) bib.parentNode.insertBefore(sec, bib);
    else article.appendChild(sec);
    document.body.classList.add('m-notes-on');
  }

  // Proofs fold. The page carries each as an open <details>, so it reads
  // open with scripts off; here they start folded, open for print, and
  // open when a link or the app's sync lands inside one.
  var proofs = article.querySelectorAll('details.ltx_proof');
  /** @param {Node} to */
  function reveal(to) {
    /** @type {Node | null} */
    var n = to;
    for (; n && n !== article; n = n.parentNode) {
      if (n instanceof HTMLDetailsElement && !n.open) n.open = true;
    }
  }
  Array.prototype.forEach.call(proofs, function (d) {
    d.open = false;
  });
  var landed = null;
  try {
    landed = location.hash && document.getElementById(decodeURIComponent(location.hash.slice(1)));
  } catch (_) {
    landed = null;
  }
  if (landed && article.contains(landed)) {
    reveal(landed);
    if (landed.scrollIntoView) landed.scrollIntoView();
  }
  /** @type {HTMLDetailsElement[]} */
  var foldedForPrint = [];
  window.addEventListener('beforeprint', function () {
    Array.prototype.forEach.call(proofs, function (d) {
      if (!d.open) {
        foldedForPrint.push(d);
        d.open = true;
      }
    });
  });
  window.addEventListener('afterprint', function () {
    foldedForPrint.forEach(function (d) {
      d.open = false;
    });
    foldedForPrint = [];
  });

  // Citations preview their entry: hovering or focusing a citation link
  // shows its bibliography entry in a card beside it. The link still jumps
  // to the entry (a click, or a tap on touch), so the card is only a
  // shortcut.
  var card = el('div', 'm-cite-card');
  card.id = 'm-cite-card';
  card.setAttribute('role', 'tooltip');
  card.hidden = true;
  document.body.appendChild(card);
  /** @type {Element | null} */
  var cardFor = null;
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  var hideTimer;
  /** @param {Element} a */
  function entryOf(a) {
    var id;
    try {
      id = decodeURIComponent((a.getAttribute('href') || '').slice(1));
    } catch (_) {
      return null;
    }
    var li = id && document.getElementById(id);
    return li && li.classList.contains('ltx_bibitem') ? li : null;
  }
  /** @param {EventTarget | null} t */
  function citeLink(t) {
    var a = t instanceof Element ? t.closest('cite a[href^="#"]') : null;
    return a && article.contains(a) && entryOf(a) ? a : null;
  }
  function placeCard() {
    if (!cardFor) return;
    var r = cardFor.getBoundingClientRect();
    var vw = document.documentElement.clientWidth;
    var vh = window.innerHeight;
    var gap = 6;
    var w = card.offsetWidth;
    var h = card.offsetHeight;
    var left = Math.max(8, Math.min(r.left, vw - w - 8));
    var top = r.bottom + gap;
    if (top + h > vh - 8 && r.top - gap - h >= 8) top = r.top - gap - h;
    card.style.left = left + 'px';
    card.style.top = top + 'px';
  }
  /** @param {Element} a */
  function showCard(a) {
    clearTimeout(hideTimer);
    var entry = entryOf(a);
    if (cardFor === a || !entry) return;
    var copy = /** @type {Element} */ (entry.cloneNode(true));
    // The card is a preview, not a second entry: no ids to shadow the
    // real one, and no back-links to where the entry is cited.
    Array.prototype.forEach.call(copy.querySelectorAll('.ltx_bib_cited'), function (x) {
      x.parentNode.removeChild(x);
    });
    Array.prototype.forEach.call(copy.querySelectorAll('[id]'), function (x) {
      x.removeAttribute('id');
    });
    card.textContent = '';
    while (copy.firstChild) card.appendChild(copy.firstChild);
    if (cardFor) cardFor.removeAttribute('aria-describedby');
    cardFor = a;
    a.setAttribute('aria-describedby', card.id);
    card.hidden = false;
    placeCard();
  }
  function hideCard() {
    clearTimeout(hideTimer);
    if (!cardFor) return;
    cardFor.removeAttribute('aria-describedby');
    cardFor = null;
    card.hidden = true;
  }
  function hideSoon() {
    clearTimeout(hideTimer);
    hideTimer = setTimeout(hideCard, 200);
  }
  article.addEventListener('mouseover', function (ev) {
    var a = citeLink(ev.target);
    if (a) showCard(a);
  });
  article.addEventListener('mouseout', function (ev) {
    if (!cardFor || citeLink(ev.target) !== cardFor) return;
    if (ev.relatedTarget instanceof Node && cardFor.contains(ev.relatedTarget)) return;
    hideSoon();
  });
  card.addEventListener('mouseenter', function () {
    clearTimeout(hideTimer);
  });
  card.addEventListener('mouseleave', hideSoon);
  article.addEventListener('focusin', function (ev) {
    var a = citeLink(ev.target);
    if (a) showCard(a);
  });
  article.addEventListener('focusout', function (ev) {
    if (ev.target === cardFor) hideCard();
  });
  document.addEventListener('keydown', function (ev) {
    if (ev.key === 'Escape') hideCard();
  });
  window.addEventListener('scroll', placeCard, { passive: true });
  window.addEventListener('resize', hideCard);

  // Following an in-page link flashes where it landed, so a citation, a
  // footnote mark or a figure reference shows what it pointed at.
  /** @type {Element | null} */
  var flashed = null;
  /** @param {HTMLElement} to */
  function flash(to) {
    if (flashed) flashed.classList.remove('m-flash');
    flashed = to;
    // :target already marks the first visit; the class covers a repeat click.
    to.classList.remove('m-flash');
    void to.offsetWidth;
    to.classList.add('m-flash');
    setTimeout(function () {
      to.classList.remove('m-flash');
    }, 1800);
  }
  article.addEventListener('click', function (ev) {
    var a = ev.target instanceof Element ? ev.target.closest('a[href^="#"]') : null;
    if (!a) return;
    hideCard();
    var id;
    try {
      id = decodeURIComponent((a.getAttribute('href') || '').slice(1));
    } catch (_) {
      return;
    }
    var to = id ? document.getElementById(id) : null;
    if (!to) return;
    reveal(to);
    flash(to);
  });

  // Editor-to-article sync, forward only. The app posts the caret's section
  // and the article scrolls to it with the same flash an in-page link gets.
  // Only the embedding parent is heard (e.source === parent): a widget frame
  // or a stray page cannot steer the article. The article never replies.
  // Up here, before the contents early-return below: a single-section
  // article has no nav, but its one anchor still syncs.
  window.addEventListener('message', function (e) {
    var d = e.data;
    if (!d || d.mfw !== 1 || e.source !== parent) return;
    if (d.type !== 'article-scroll' || typeof d.id !== 'string' || !d.id) return;
    var to = document.getElementById(d.id);
    if (!to) return;
    reveal(to);
    if (to.scrollIntoView) {
      try {
        to.scrollIntoView({ block: 'start' });
      } catch (_) {
        to.scrollIntoView();
      }
    }
    flash(to);
  });

  // Contents: the list is in the page already (the article carries its own
  // `nav.m-contents`, which reads with scripts off, above the text). Here it
  // gains its place and a marker on the section in view. The exporter put it
  // in the text, before the abstract (top) or after it (left, margin and
  // inline); left moves beside the text when main has room, and margin into
  // the margin left of the centered text. It is always open.
  // Defensive: the exporter omits the nav when paper.reader.contents is off,
  // but a preview reuse may carry one anyway.
  var place = (manifest.paper && manifest.paper.reader && manifest.paper.reader.contents) || 'left';
  var nav = article.querySelector('nav.m-contents');
  if (nav && place === 'off') {
    nav.remove();
  }
  nav = article.querySelector('nav.m-contents');
  if (!nav) return;
  var menu = nav;
  /** @type {Record<string, Element>} */
  var links = {};
  /** @type {{id: string, h: Element}[]} */
  var items = [];
  Array.prototype.forEach.call(menu.querySelectorAll('a[href^="#"]'), function (a) {
    var id = (a.getAttribute('href') || '').slice(1);
    var target = id && document.getElementById(id);
    if (!target) return;
    var h = target.querySelector('h2, h3, h4, h5, h6') || target;
    links[id] = a;
    items.push({ id: id, h: h });
  });
  if (!items.length) return;
  if (place === 'left') article.classList.add('m-has-contents');
  if (place === 'margin') document.body.classList.add('m-contents-margin');
  // Beside the text is room in the main element (a host may make it narrower
  // than the window): reader.css's container query makes the article a grid,
  // and the script follows what the stylesheet chose.
  function beside() {
    return window.getComputedStyle(article).display === 'grid';
  }

  // Scroll-spy: the last heading above a line a quarter down the screen;
  // none before the first one gets there.
  /** @type {string | null} */
  var current = null;
  var queued = false;
  function spy() {
    queued = false;
    var line = window.innerHeight * 0.25;
    var hit = null;
    for (var i = 0; i < items.length; i++) {
      if (items[i].h.getBoundingClientRect().top <= line) hit = items[i];
      else break;
    }
    var id = hit ? hit.id : null;
    if (current === id) return;
    if (current && links[current]) {
      links[current].classList.remove('m-active');
      links[current].removeAttribute('aria-current');
    }
    current = id;
    if (!current) return;
    var a = links[current];
    a.classList.add('m-active');
    a.setAttribute('aria-current', 'location');
    if (beside() && menu.scrollHeight > menu.clientHeight && a instanceof HTMLElement) {
      menu.scrollTop = Math.max(0, a.offsetTop - menu.clientHeight / 2);
    }
  }
  window.addEventListener(
    'scroll',
    function () {
      if (!queued) {
        queued = true;
        requestAnimationFrame(spy);
      }
    },
    { passive: true },
  );
  window.addEventListener('resize', spy);
  spy();
})();
