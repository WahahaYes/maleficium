// @ts-check
/** @typedef {import('../schemas/types').BundleManifest} BundleManifest */
/** @typedef {import('../schemas/types').WidgetRecord} WidgetRecord */
/** @typedef {import('../schemas/types').ParamRecord} ParamRecord */
/** @typedef {import('../schemas/types').AssetRecord} AssetRecord */
/** @typedef {import('../schemas/types').EquationRecord} EquationRecord */
/** @typedef {import('../schemas/types').SelectionKind} SelectionKind */
/** @typedef {import('../schemas/types').ColorMode} ColorMode */
/** @typedef {import('../schemas/types').BridgeInit} BridgeInit */
/** @typedef {import('../schemas/types').SourceMeta} SourceMeta */
/** @typedef {ParamRecord['default']} ParamValue */
/** @typedef {import('../schemas/types').BoundSelection['value']} SelectionValue */
/** @typedef {(name: string, value: ParamValue, source: string) => void} ParamListener */
/** @typedef {{light?: Record<string, string>, dark?: Record<string, string>}} TokenSets */
/** @typedef {TokenSets & {plates?: Record<string, TokenSets & {mode: ColorMode}>}} ThemeIsland */
/** A widget the page may mount: a manifest record, or a live equation's.
 *  @typedef {Pick<WidgetRecord, 'id' | 'type' | 'runtime' | 'alt' | 'sources'> & Partial<WidgetRecord>} Mountable */
/** A mounted widget's frame.
 *  @typedef {{id: string, fig: Element, win: Window, started: boolean, protocol?: 1 | 2,
 *    inited?: boolean, player?: HTMLIFrameElement | null, height?: number, sizing?: boolean,
 *    applied?: number}} Frame */
// Document params (bridge protocol 2), shared by every part of the page:
// the widget frames, the inline live equations, and the values and controls
// a paper places in its text. The manifest declares each param once
// (`params`: its type, rules, default and one owner, `paper` or a widget
// id). The store holds every value; `set` takes a change only from the
// owner and within the rules, and tells every listener with its source.
var mfwParams = (function () {
  'use strict';
  /** @type {Partial<BundleManifest>} */
  var manifest = {};
  try {
    var el = document.getElementById('mfw-manifest');
    manifest = el ? JSON.parse(el.textContent || '') || {} : {};
  } catch (_) {
    manifest = {};
  }
  var declared = manifest.params && typeof manifest.params === 'object' ? manifest.params : {};
  /** @type {Record<string, {spec: ParamRecord, value: ParamValue}>} */
  var params = {};
  /** @type {ParamListener[]} */
  var listeners = [];
  /** @param {ParamRecord} spec @param {unknown} v @returns {v is ParamValue} */
  function valueOk(spec, v) {
    if (spec.type === 'boolean') return typeof v === 'boolean';
    if (spec.type === 'string') {
      if (typeof v !== 'string' || v.length > (spec.maxLength || 200)) return false;
      return !Array.isArray(spec.enum) || spec.enum.indexOf(v) >= 0;
    }
    if (typeof v !== 'number' || !isFinite(v)) return false;
    if (spec.type === 'integer' && Math.floor(v) !== v) return false;
    if (spec.type !== 'number' && spec.type !== 'integer') return false;
    if (typeof spec.minimum === 'number' && v < spec.minimum) return false;
    return !(typeof spec.maximum === 'number' && v > spec.maximum);
  }
  Object.keys(declared).forEach(function (n) {
    var spec = declared[n];
    if (spec && typeof spec === 'object' && valueOk(spec, spec.default)) {
      params[n] = { spec: spec, value: spec.default };
    }
  });
  return {
    /** The param's rules, or undefined when the page has no such param.
     *  @param {string} name */
    spec: function (name) {
      return params[name] && params[name].spec;
    },
    /** The param's current value. @param {string} name */
    get: function (name) {
      return params[name] && params[name].value;
    },
    /** Sets the value for `source` (`paper` or a widget id): null when it
     *  took, else why not. Listeners hear `(name, value, source)`.
     *  @param {string} name @param {unknown} value @param {string} source */
    set: function (name, value, source) {
      var p = params[name];
      if (!p) return 'no such param';
      if (p.spec.owner !== source) return 'it belongs to ' + p.spec.owner;
      if (!valueOk(p.spec, value)) return 'the value breaks its rules';
      if (p.value === value) return null;
      p.value = value;
      listeners.forEach(function (f) {
        f(name, value, source);
      });
      return null;
    },
    /** Calls `f(name, value, source)` after every change. @param {ParamListener} f */
    listen: function (f) {
      listeners.push(f);
    },
  };
})();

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
  if (FOLDER && location.protocol === 'file:') {
    var main = document.querySelector('main');
    if (!main) return;
    main.textContent = '';
    var p = document.createElement('p');
    p.className = 'unsupported';
    p.textContent =
      'This is the folder export, and it needs to be served over http or https (a static host such as GitHub Pages). Browsers do not let a page opened from a file read its own assets. Open the single-file export instead, or serve this folder.';
    main.appendChild(p);
    return;
  }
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

  /** @type {Record<string, Mountable>} */
  var widgets = {};
  (Array.isArray(manifest.widgets) ? manifest.widgets : []).forEach(function (w) {
    if (w && typeof w.id === 'string') widgets[w.id] = w;
  });
  /** @type {Frame[]} */
  var frames = [];
  // Each widget binds params under its own local names (`widget.params`:
  // local name to the document's). The reader relays every change (from
  // the owner, through mfwParams) to every other widget that binds the
  // param; a write from anyone else, or a value outside the param's rules,
  // is dropped and logged. A widget mounted later gets the current value in
  // its init.
  /** @param {Mountable | undefined} w @returns {Record<string, string>} */
  function bindsOf(w) {
    return w && w.params && typeof w.params === 'object' ? w.params : {};
  }
  // What a protocol 2 init carries: each bound param under its local name.
  /** @param {Mountable} w */
  function paramsFor(w) {
    var b = bindsOf(w);
    /** @type {NonNullable<BridgeInit['params']>} */
    var out = {};
    Object.keys(b).forEach(function (local) {
      var s = mfwParams.spec(b[local]);
      if (!s) return;
      /** @type {import('../schemas/types').BoundParam} */
      var e = { value: mfwParams.get(b[local]), writable: s.owner === w.id, type: s.type };
      if (s.minimum != null) e.minimum = s.minimum;
      if (s.maximum != null) e.maximum = s.maximum;
      if (s.step != null) e.step = s.step;
      if (s.enum != null) e.enum = s.enum;
      out[local] = e;
    });
    return out;
  }
  /** @param {Mountable} w @param {string} local @param {string} why */
  function refuse(w, local, why) {
    console.warn('maleficium: widget ' + w.id + ' cannot set param ' + local + ': ' + why);
  }
  // A widget's own write, under its local name.
  /** @param {Frame} rec @param {unknown} local @param {unknown} value */
  function setParam(rec, local, value) {
    var w = widgets[rec.id],
      name = typeof local === 'string' ? bindsOf(w)[local] : undefined;
    if (typeof local !== 'string' || !name || !mfwParams.spec(name))
      return refuse(w, String(local), 'it binds no such param');
    var why = mfwParams.set(name, value, w.id);
    if (why) refuse(w, local, why);
  }
  // A change from anyone: every other initialised protocol 2 frame that
  // binds the param hears it under its own local name.
  mfwParams.listen(function (name, value, source) {
    frames.forEach(function (f) {
      if (f.id === source || f.protocol !== 2 || !f.inited) return;
      var b = bindsOf(widgets[f.id]);
      Object.keys(b).forEach(function (l) {
        if (b[l] === name) f.win.postMessage({ mfw: 1, type: 'param', name: l, value: value }, '*');
      });
    });
  });
  // Document selections (`manifest.selections`: each one's kind) have no
  // owner: every widget that binds one (`widget.selections`: local name to
  // the document's) may set it with `select`, null clearing it, and every
  // other initialised protocol 2 binder hears `selection` under its own
  // local name. A name the widget does not bind, or a value not of the
  // selection's kind, is dropped and logged. A widget mounted later gets
  // the current value in its init.
  var selDeclared =
    manifest.selections && typeof manifest.selections === 'object' ? manifest.selections : {};
  /** @type {Record<string, SelectionValue>} */
  var selValues = {};
  var MAX_KEYS = 1000;
  /** @param {string} name @returns {SelectionKind | null} */
  function selKind(name) {
    var d = Object.prototype.hasOwnProperty.call(selDeclared, name) ? selDeclared[name] : null;
    return d && (d.kind === 'keys' || d.kind === 'interval') ? d.kind : null;
  }
  /** @param {SelectionKind} kind @param {unknown} v @returns {v is SelectionValue} */
  function selValueOk(kind, v) {
    if (v === null) return true;
    if (!Array.isArray(v)) return false;
    /** @param {unknown} x @returns {x is number} */
    var num = function (x) {
      return typeof x === 'number' && isFinite(x);
    };
    if (kind === 'interval') return v.length === 2 && num(v[0]) && num(v[1]) && v[0] <= v[1];
    return (
      v.length <= MAX_KEYS &&
      v.every(function (x) {
        return num(x) || (typeof x === 'string' && x.length <= 200);
      })
    );
  }
  /** @param {Mountable | undefined} w @returns {Record<string, string>} */
  function selectionsOf(w) {
    return w && w.selections && typeof w.selections === 'object' ? w.selections : {};
  }
  // What a protocol 2 init carries: each bound selection under its local name.
  /** @param {Mountable} w */
  function selectionsFor(w) {
    var b = selectionsOf(w);
    /** @type {NonNullable<BridgeInit['selections']>} */
    var out = {};
    Object.keys(b).forEach(function (local) {
      var kind = selKind(b[local]);
      if (!kind) return;
      var v = selValues[b[local]];
      out[local] = { kind: kind, value: v === undefined ? null : v };
    });
    return out;
  }
  /** @param {Frame} rec @param {unknown} local @param {unknown} value */
  function select(rec, local, value) {
    var w = widgets[rec.id],
      name = typeof local === 'string' ? selectionsOf(w)[local] : undefined,
      kind = name ? selKind(name) : null;
    if (!name || !kind || !selValueOk(kind, value)) {
      var why = !kind
        ? 'it binds no such selection'
        : 'the value is not ' + (kind === 'keys' ? 'a list of keys' : 'a [low, high] range');
      console.warn(
        'maleficium: widget ' + w.id + ' cannot set selection ' + String(local) + ': ' + why,
      );
      return;
    }
    var v = value === null ? null : value.slice();
    if (
      JSON.stringify(selValues[name] === undefined ? null : selValues[name]) === JSON.stringify(v)
    )
      return;
    selValues[name] = v;
    frames.forEach(function (f) {
      if (f.id === rec.id || f.protocol !== 2 || !f.inited) return;
      var b = selectionsOf(widgets[f.id]);
      Object.keys(b).forEach(function (l) {
        if (b[l] === name) f.win.postMessage({ mfw: 1, type: 'selection', name: l, value: v }, '*');
      });
    });
  }
  // A widget that fails gives its place back to the poster: the frame is
  // hidden again and the caption says so. A figure goes live only when its
  // widget reports painted (`status loaded`): until then the poster covers
  // the frame, so a screenshot never catches a mounted-but-blank widget.
  /** @param {Element} fig */
  function fail(fig) {
    frames.forEach(function (r) {
      if (r.fig === fig) closePlayer(r);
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
        /** @type {1 | 2} */
        var protocol = rec.protocol === 2 ? 2 : 1;
        /** @type {BridgeInit & {mfw: 1}} */
        var msg = {
          mfw: 1,
          type: 'init',
          protocol: protocol,
          widgetId: w.id,
          runtime: w.runtime || '',
          alt: w.alt || '',
          options: w.options || {},
          theme: theme(rec.id),
          sources: sources,
          params: protocol === 2 ? paramsFor(w) : undefined,
          selections: protocol === 2 ? selectionsFor(w) : undefined,
        };
        rec.win.postMessage(msg, '*', bufs);
        // Its init holds every value up to now; later changes are relayed.
        rec.inited = true;
        // An html folder that also speaks the bridge went live when its
        // frame loaded: it stays live, never back to loading.
        if (!rec.fig.classList.contains('live')) rec.fig.setAttribute('data-state', 'loading');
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
      if (d.type === 'ready' && !frames[i].started) {
        frames[i].started = true;
        // The highest protocol both sides speak: a runtime that lists none
        // is protocol 1, and never hears a param message.
        frames[i].protocol = Array.isArray(d.protocols) && d.protocols.indexOf(2) >= 0 ? 2 : 1;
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
      else if (d.type === 'param-set' && frames[i].protocol === 2)
        setParam(frames[i], d.name, d.value);
      else if (d.type === 'select' && frames[i].protocol === 2) select(frames[i], d.name, d.value);
      else if (d.type === 'player-open') openPlayer(frames[i], d);
      else if (d.type === 'player-move') movePlayer(frames[i], d.rect);
      else if (d.type === 'player-close') closePlayer(frames[i]);
      return;
    }
  });
  // Video players. A widget frame has no origin, so a provider's player
  // cannot run inside it: a runtime that declares the provider
  // (capabilities.players) asks with `player-open`, and the page frames the
  // player over the widget at the rect it gives, in the widget's own
  // pixels. One player per widget; `player-move` places it again and
  // `player-close` removes it. The page answers `player` with the state:
  // `open`, `closed`, or `refused` (a provider the widget or this page does
  // not allow, such as in the app's Article tab, or an id it does not issue).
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
    rec.win.postMessage({ mfw: 1, type: 'player', state: state }, '*');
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
  /** @param {Frame} rec @param {{provider?: unknown, video?: unknown, rect?: unknown}} d */
  function openPlayer(rec, d) {
    var w = widgets[rec.id];
    var listed = w && (manifest.runtimes || {})[w.runtime];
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
    closePlayer(rec, true);
    var f = document.createElement('iframe');
    f.className = 'm-player';
    f.setAttribute('title', w.alt || 'Video');
    f.setAttribute('sandbox', 'allow-scripts allow-same-origin allow-popups allow-presentation');
    f.setAttribute('allow', 'autoplay; encrypted-media; picture-in-picture; fullscreen');
    f.setAttribute('allowfullscreen', '');
    f.setAttribute('referrerpolicy', 'strict-origin-when-cross-origin');
    f.src = p.url.replace('{id}', d.video);
    place(f, r);
    var frame = rec.fig.querySelector('.frame');
    if (frame) frame.appendChild(f);
    rec.player = f;
    f.focus();
    tell(rec, 'open');
  }
  /** @param {Frame} rec @param {unknown} rect */
  function movePlayer(rec, rect) {
    var r = rectOf(rect);
    if (rec.player && r) place(rec.player, r);
  }
  /** @param {Frame} rec @param {boolean} [quiet] */
  function closePlayer(rec, quiet) {
    if (!rec.player) return;
    rec.player.remove();
    rec.player = null;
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
  // under it first).
  /** @param {Frame} rec @param {unknown} h */
  function size(rec, h) {
    if (typeof h !== 'number' || !isFinite(h) || h <= 0) return;
    rec.height = h;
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
  // A single-file widget is mounted inside a wrapper document of its own.
  // Navigating a frame is checked against its parent's frame-src, and the
  // reader's is the union of every widget's frame origins; the wrapper's
  // names this widget's only, so a widget cannot navigate its own frame to
  // another widget's origin. The wrapper relays the bridge both ways (the
  // widget's parent is the wrapper) and keeps the widget's sandbox.
  var WRAP_DIRECTIVE = 'frame-src';
  var RELAY =
    'addEventListener("message",function(e){var f=document.querySelector("iframe");if(!f)return;' +
    'var d=e.data,t=[];if(e.source===f.contentWindow){parent.postMessage(d,"*");return}' +
    'if(e.source!==parent)return;if(d&&d.sources)for(var k in d.sources)' +
    'if(d.sources[k]&&d.sources[k].bytes instanceof ArrayBuffer)t.push(d.sources[k].bytes);' +
    'f.contentWindow.postMessage(d,"*",t)})';
  /** @param {string} s */
  function attr(s) {
    return String(s).replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;');
  }
  /** @param {Mountable} w @param {string} doc */
  function wrap(w, doc) {
    var origins = ((w.csp || {}).frameDomains || []).join(' ') || "'none'";
    return (
      '<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="' +
      attr(WRAP_DIRECTIVE + ' ' + origins) +
      '"><style>html,body{margin:0;height:100%;overflow:hidden}' +
      'iframe{border:0;display:block;width:100%;height:100%}</style><script>' +
      RELAY +
      '<\/script><iframe sandbox="allow-scripts" referrerpolicy="no-referrer" title="' +
      attr(w.alt || w.id) +
      '" srcdoc="' +
      attr(doc) +
      '"></iframe>'
    );
  }
  // A widget this copy cannot run keeps its poster and says why: no record,
  // a fallback, a runtime the manifest does not list, or no document to
  // mount. A figure the in-app article marked for approval keeps
  // its poster and offers approval instead: the button only asks the app
  // (a message the app may ignore); the widget itself never runs here.
  /** @param {Element} fig @param {Mountable | undefined} w */
  function posterOnly(fig, w) {
    fig.setAttribute('data-state', 'poster-only');
    if (fig.getAttribute('data-approval') === 'required') {
      approvalButton(fig);
      return;
    }
    if (fig.querySelector('.m-widget-note')) return;
    var name = (w && (w.runtime || w.type)) || fig.getAttribute('data-type') || 'unknown';
    var p = document.createElement('p');
    p.className = 'm-widget-note';
    p.textContent =
      'Interactive version unavailable: this reader does not know runtime ' + String(name) + '.';
    fig.appendChild(p);
  }
  /** @param {Element} fig */
  function approvalButton(fig) {
    if (fig.querySelector('.m-approve')) return;
    var b = document.createElement('button');
    b.type = 'button';
    b.className = 'm-approve';
    var id = fig.getAttribute('data-widget') || 'this widget';
    b.textContent = 'Approve';
    b.setAttribute('aria-label', 'Approve ' + id + ' so it can run here');
    b.addEventListener('click', function () {
      try {
        parent.postMessage({ mfw: 1, type: 'approve-widget', widgetId: id }, '*');
      } catch (_) {
        /* no app listening: the poster stays */
      }
    });
    fig.appendChild(b);
  }
  // Every widget runs a runtime the manifest lists: built-in, custom or an
  // html folder's.
  /** @param {Mountable | undefined} w @returns {w is Mountable} */
  function runnable(w) {
    if (!w || w.fallback) return false;
    if (w.type === 'liveeq') return true;
    return Object.prototype.hasOwnProperty.call(manifest.runtimes || {}, w.runtime);
  }
  // The document a widget's frame gets: the folded document of a
  // single-file bundle (null when it carries none), or the folder's own
  // file. Read only here, at mount.
  /** @param {Mountable} w @returns {string | null} */
  function documentOf(w) {
    if (FOLDER) return w.entry || null;
    var all = docs || (docs = /** @type {Record<string, unknown>} */ (island('mfw-widgets')));
    var doc = all[w.type === 'liveeq' ? w.runtime : w.id];
    return typeof doc === 'string' ? doc : null;
  }
  // The kit modules a widget runs, in the order they are spliced in
  // (dependencies first); html folders and liveeq have none.
  /** @param {Mountable} w @returns {string[]} */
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
  /** @param {Mountable} w @param {string[]} names @param {(doc: string) => void} done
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
  // A live equation with mode=widget runs as the liveeq@1 widget, which the
  // bundle ships once (a folder's equations/index.html, or the widget island
  // under its ref). The equation stays in the article as the widget's
  // poster, in a mount figure made here; the widget gets the equation's
  // record and its MathML in init.
  (Array.isArray(manifest.equations) ? manifest.equations : []).forEach(function (eq) {
    if (!eq || eq.mode !== 'widget' || typeof eq.id !== 'string') return;
    var math = document.querySelector('math.m-liveeq-' + eq.id);
    if (!math) return;
    var host = math.closest('table.ltx_equation') || math;
    if (!host.parentNode) return;
    var fig = document.createElement('figure');
    fig.className = 'm-liveeq-widget';
    fig.setAttribute('data-widget', eq.id);
    fig.setAttribute('data-type', 'liveeq');
    var frame = document.createElement('div');
    frame.className = 'frame';
    var poster = document.createElement('div');
    poster.className = 'poster';
    host.parentNode.insertBefore(fig, host);
    poster.appendChild(host);
    frame.appendChild(poster);
    fig.appendChild(frame);
    widgets[eq.id] = {
      id: eq.id,
      type: 'liveeq',
      runtime: 'liveeq@1',
      alt: eq.alt || '',
      entry: 'equations/index.html',
      options: { equation: eq, mathml: math.outerHTML },
      sources: {},
      // The document params it uses, each under its own name.
      params: (eq.params || []).reduce(
        /** @param {Record<string, string>} b @param {EquationRecord['params'][number]} p */
        function (b, p) {
          if (p.document) b[p.name] = p.name;
          return b;
        },
        {},
      ),
    };
  });
  // Widgets mount lazily: each figure shows its poster until it comes near
  // the screen (half a screen ahead) while the page is visible, and only
  // then gets its frame and its runtime. A figure held back for approval
  // never mounts. Once mounted a widget stays mounted.
  /** @typedef {{fig: Element, w: Mountable, near: boolean}} Waiting */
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
      if (!runnable(w) || fig.getAttribute('data-approval') === 'required') {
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
  /** @param {Element} fig @param {Mountable} w */
  function mount(fig, w) {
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
  // Mounts the frame. A folder widget without the kit is its own file; every
  // other document is the frame's own text.
  /** @param {Element} fig @param {Mountable} w @param {string | null} doc @param {boolean} spliced */
  function mountFrame(fig, w, doc, spliced) {
    var frame = fig.querySelector('.frame');
    if (doc === null || !frame) {
      posterOnly(fig, w);
      return;
    }
    fig.removeAttribute('data-state');
    var f = document.createElement('iframe');
    f.setAttribute('sandbox', 'allow-scripts');
    f.setAttribute('title', w.alt || w.id);
    f.setAttribute('referrerpolicy', 'no-referrer');
    frame.appendChild(f);
    if (!f.contentWindow) return;
    /** @type {Frame} */
    var rec = { id: w.id, fig: fig, win: f.contentWindow, started: false };
    frames.push(rec);
    // An html folder need not speak the host protocol: it is shown once it has loaded.
    if (String(w.runtime).indexOf('html:') === 0) {
      f.addEventListener('load', function () {
        if (fig.getAttribute('data-state') === 'error') return;
        fig.classList.add('live');
        fig.setAttribute('data-state', 'ready');
        applySize(rec);
      });
    }
    if (FOLDER && !spliced) f.src = doc;
    else f.srcdoc = wrap(w, doc);
  }
})();

// An embedding app (the in-app Article tab) hears where each figure
// settled: its widget painted, failed, keeps its poster, or waits for the
// user's approval. Each state is told once per figure; a page that is not
// framed tells nothing.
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
    if (state === 'poster-only' && fig.getAttribute('data-approval') === 'required')
      state = 'approval-required';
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

// Live equations (manifest.equations) with mode=inline: under each one, a slider and a
// number box per param of its own and a reset. Moving one rewrites the param's tokens
// and recomputes every result in the equation's MathML in place, with the
// formula interpreter the page carries as mfwExpr (embed-runtime/src/
// expr.ts: data, never eval). A document param the equation uses has no
// control there: the equation follows mfwParams. Each document param the
// paper owns also shows its value where the text names it, and a slider
// and number box where the text places its control. The article holds the
// PDF's values, so with scripts off it reads as the PDF does.
(function () {
  'use strict';
  var found = window.mfwExpr;
  var el = document.getElementById('mfw-manifest');
  /** @type {Partial<BundleManifest>} */
  var manifest;
  try {
    manifest = el ? JSON.parse(el.textContent || '') : {};
  } catch (_) {
    manifest = {};
  }
  var eqs = Array.isArray(manifest.equations) ? manifest.equations : [];
  if (!found) return;
  var expr = found;
  /** @param {number} v @param {number} places */
  function shown(v, places) {
    var s = expr.format(v, places);
    return s === null ? '?' : s.replace(/^-/, '−');
  }
  eqs.forEach(function (eq) {
    // mode=widget runs in its own frame (the liveeq@1 widget, above).
    if (eq.mode === 'widget') return;
    var found = document.querySelector('math.m-liveeq-' + eq.id);
    if (!found || !Array.isArray(eq.params) || !eq.params.length) return;
    var math = found;
    var names = eq.params.map(function (p) {
      return p.name;
    });
    var own = eq.params.filter(function (p) {
      return !p.document;
    });
    var results = (eq.results || []).map(function (r) {
      var p = expr.parse(String(r.formula), names);
      return { n: r.n, places: r.places, expr: p.ok ? p.expr : null };
    });
    /** @type {Record<string, number>} */
    var values = {};
    eq.params.forEach(function (p) {
      var v = p.document ? mfwParams.get(p.name) : undefined;
      values[p.name] = typeof v === 'number' ? v : p.default;
    });
    var controls = document.createElement('div');
    controls.className = 'm-liveeq-controls';
    controls.setAttribute('role', 'group');
    controls.setAttribute(
      'aria-label',
      eq.alt || (eq.number ? 'Equation (' + eq.number + ')' : 'Live equation'),
    );
    var live = document.createElement('p');
    live.className = 'm-liveeq-live';
    live.setAttribute('aria-live', 'polite');
    /** @type {Record<string, {range: HTMLInputElement, number: HTMLInputElement}>} */
    var inputs = {};
    /** @param {boolean} announce */
    function update(announce) {
      eq.params.forEach(function (p) {
        var text = shown(values[p.name], p.places);
        Array.prototype.forEach.call(math.querySelectorAll('.m-param-' + p.name), function (t) {
          t.textContent = text;
        });
        if (!inputs[p.name]) return;
        inputs[p.name].range.value = String(values[p.name]);
        inputs[p.name].number.value = String(values[p.name]);
      });
      /** @type {string[]} */
      var said = [];
      results.forEach(function (r) {
        if (!r.expr) return;
        var text = shown(expr.evaluate(r.expr, values), r.places);
        Array.prototype.forEach.call(math.querySelectorAll('.m-result-' + r.n), function (t) {
          t.textContent = text;
        });
        said.push(text);
      });
      if (announce) live.textContent = said.join(', ');
    }
    own.forEach(function (p) {
      var row = document.createElement('label');
      row.className = 'm-liveeq-param';
      var name = document.createElement('span');
      name.className = 'm-liveeq-name';
      name.textContent = p.name;
      var range = document.createElement('input');
      range.type = 'range';
      var number = document.createElement('input');
      number.type = 'number';
      [range, number].forEach(function (i) {
        i.min = String(p.min);
        i.max = String(p.max);
        i.step = String(p.step);
        i.value = String(p.default);
      });
      range.setAttribute('aria-label', p.name);
      number.setAttribute('aria-label', p.name + ' value');
      range.addEventListener('input', function () {
        values[p.name] = Number(range.value);
        update(true);
      });
      number.addEventListener('change', function () {
        var v = Number(number.value);
        if (number.value !== '' && isFinite(v))
          values[p.name] = Math.min(p.max, Math.max(p.min, v));
        update(true);
      });
      inputs[p.name] = { range: range, number: number };
      row.appendChild(name);
      row.appendChild(range);
      row.appendChild(number);
      controls.appendChild(row);
    });
    if (own.length) {
      var reset = document.createElement('button');
      reset.type = 'button';
      reset.className = 'm-liveeq-reset';
      reset.textContent = 'Reset';
      reset.addEventListener('click', function () {
        own.forEach(function (p) {
          values[p.name] = p.default;
        });
        update(true);
      });
      controls.appendChild(reset);
    }
    // An equation with no param of its own gets no controls, only the
    // region that announces its results.
    controls.appendChild(live);
    var host = math.closest('table.ltx_equation') || math;
    if (host.parentNode)
      host.parentNode.insertBefore(own.length ? controls : live, host.nextSibling);
    mfwParams.listen(function (name, value) {
      if (
        typeof value !== 'number' ||
        !eq.params.some(function (p) {
          return p.document && p.name === name;
        })
      )
        return;
      values[name] = value;
      update(true);
    });
    update(false);
  });

  var declared = manifest.params && typeof manifest.params === 'object' ? manifest.params : {};
  Object.keys(declared).forEach(function (name) {
    var spec = mfwParams.spec(name);
    if (!spec || (spec.type !== 'number' && spec.type !== 'integer')) return;
    var places = typeof spec.places === 'number' ? spec.places : 0;
    var lo = typeof spec.minimum === 'number' ? spec.minimum : -Infinity;
    var hi = typeof spec.maximum === 'number' ? spec.maximum : Infinity;
    var texts = document.querySelectorAll('.m-docparam-' + name);
    /** @type {HTMLInputElement[]} */
    var inputs = [];
    // A param a widget took over shows in the text; only the widget sets it
    // (the exporter refuses a \paramcontrol on it).
    Array.prototype.forEach.call(
      spec.owner === 'paper' ? document.querySelectorAll('.m-paramcontrol-' + name) : [],
      function (h) {
        var range = document.createElement('input');
        range.type = 'range';
        range.className = 'm-paramcontrol-range';
        var number = document.createElement('input');
        number.type = 'number';
        number.className = 'm-paramcontrol-number';
        [range, number].forEach(function (i) {
          i.min = String(spec.minimum);
          i.max = String(spec.maximum);
          i.step = String(spec.step);
        });
        range.setAttribute('aria-label', name);
        number.setAttribute('aria-label', name + ' value');
        range.addEventListener('input', function () {
          mfwParams.set(name, Number(range.value), 'paper');
        });
        number.addEventListener('change', function () {
          var v = Number(number.value);
          if (number.value !== '' && isFinite(v))
            mfwParams.set(name, Math.min(hi, Math.max(lo, v)), 'paper');
          show(mfwParams.get(name));
        });
        h.textContent = '';
        h.appendChild(range);
        h.appendChild(number);
        inputs.push(range, number);
      },
    );
    /** @param {ParamValue} v */
    function show(v) {
      var text = shown(Number(v), places);
      Array.prototype.forEach.call(texts, function (t) {
        t.textContent = text;
      });
      inputs.forEach(function (i) {
        i.value = String(v);
      });
    }
    mfwParams.listen(function (n, v) {
      if (n === name) show(v);
    });
    show(mfwParams.get(name));
  });
})();
