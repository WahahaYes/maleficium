(function(mkit_layout) {
	/** The protocols this side speaks, announced in `ready`. */
	var PROTOCOLS = [1, 2];
	var isObject = (v) => typeof v === "object" && v !== null && !Array.isArray(v);
	/** The most tokens one message may set. */
	var MAX_TOKENS = 128;
	/**
	* Whether every `"` or `'` string in `v` is closed by its own quote, and every `(` and `[`
	* outside strings by its own `)` or `]`, in order.
	*/
	function balanced(v) {
		let quote = null;
		const closers = [];
		for (const c of v) if (quote !== null) {
			if (c === quote) quote = null;
		} else if (c === "\"" || c === "'") quote = c;
		else if (c === "(") closers.push(")");
		else if (c === "[") closers.push("]");
		else if ((c === ")" || c === "]") && closers.pop() !== c) return false;
		return quote === null && closers.length === 0;
	}
	/**
	* Whether `v` cannot break out of its declaration: it is not blank, has no `;`, brace,
	* `<`, backslash, newline, `url(`, `/*` or `*\/`, and its strings, parentheses and
	* brackets all close (the check src-tauri/core/src/theme.rs makes).
	*/
	function tokenValueOk(v) {
		return !/^[ \t\n\r\f]*$/.test(v) && !/[;{}<\\\n\r\f]/.test(v) && !/url\(|\/\*|\*\//i.test(v) && balanced(v);
	}
	/** Keeps only `--m-*` tokens whose values pass [tokenValueOk]; anything else is dropped. */
	function cleanTokens(v) {
		const out = {};
		if (!isObject(v)) return out;
		for (const [k, val] of Object.entries(v)) {
			if (Object.keys(out).length >= MAX_TOKENS) break;
			if (/^--m-[a-z0-9-]{1,40}$/.test(k) && typeof val === "string" && tokenValueOk(val)) out[k] = val;
		}
		return out;
	}
	function parseTheme(v) {
		if (!isObject(v) || v.mode !== "light" && v.mode !== "dark") return null;
		return {
			mode: v.mode,
			tokens: cleanTokens(v.tokens)
		};
	}
	var PARAM_TYPES = [
		"string",
		"number",
		"integer",
		"boolean"
	];
	var NAME = /^[a-z][a-z0-9]{0,23}$/;
	/** A param value of the shape a host may send: a short string, a finite number or a boolean. */
	function paramValueOk(v) {
		if (typeof v === "boolean") return true;
		if (typeof v === "number") return Number.isFinite(v);
		return typeof v === "string" && v.length <= 200;
	}
	/** Validates protocol 2's `params` record; a malformed entry is dropped. */
	function parseParams(v) {
		const out = {};
		if (!isObject(v)) return out;
		for (const [k, p] of Object.entries(v)) {
			if (!NAME.test(k) || !isObject(p) || !paramValueOk(p.value)) continue;
			if (typeof p.type !== "string" || !PARAM_TYPES.includes(p.type)) continue;
			const num = (x) => typeof x === "number" && Number.isFinite(x) ? x : void 0;
			const param = {
				value: p.value,
				writable: p.writable === true,
				type: p.type
			};
			const [minimum, maximum, step] = [
				num(p.minimum),
				num(p.maximum),
				num(p.step)
			];
			if (minimum !== void 0) param.minimum = minimum;
			if (maximum !== void 0) param.maximum = maximum;
			if (step !== void 0) param.step = step;
			if (Array.isArray(p.enum) && p.enum.every((e) => typeof e === "string")) param.enum = p.enum;
			out[k] = param;
		}
		return out;
	}
	/** Whether `v` is a value a selection of `kind` may hold. */
	function selectionValueOk(kind, v) {
		if (v === null) return true;
		if (!Array.isArray(v)) return false;
		if (kind === "interval") return v.length === 2 && v.every((x) => typeof x === "number" && Number.isFinite(x)) && v[0] <= v[1];
		return v.length <= 1e3 && v.every((x) => typeof x === "number" && Number.isFinite(x) || typeof x === "string" && x.length <= 200);
	}
	/** Validates protocol 2's `selections` record; a malformed entry is dropped. */
	function parseSelections(v) {
		const out = {};
		if (!isObject(v)) return out;
		for (const [k, s] of Object.entries(v)) {
			if (!NAME.test(k) || !isObject(s)) continue;
			if (s.kind !== "keys" && s.kind !== "interval") continue;
			if (!selectionValueOk(s.kind, s.value)) continue;
			out[k] = {
				kind: s.kind,
				value: s.value
			};
		}
		return out;
	}
	/** Validates an `init` message body; null when its shape is wrong. */
	function parseInit(data) {
		if (!isObject(data) || data.type !== "init") return null;
		if (data.protocol !== 1 && data.protocol !== 2) return null;
		const theme = parseTheme(data.theme);
		if (!theme || !isObject(data.sources)) return null;
		const sources = {};
		for (const [role, s] of Object.entries(data.sources)) {
			if (!isObject(s) || !(s.bytes instanceof ArrayBuffer)) return null;
			sources[role] = {
				name: typeof s.name === "string" ? s.name : role,
				mime: typeof s.mime === "string" ? s.mime : "",
				sha256: typeof s.sha256 === "string" ? s.sha256 : "",
				bytes: s.bytes
			};
		}
		return {
			protocol: data.protocol,
			widgetId: typeof data.widgetId === "string" ? data.widgetId : "",
			runtime: typeof data.runtime === "string" ? data.runtime : "",
			alt: typeof data.alt === "string" ? data.alt : "",
			options: isObject(data.options) ? data.options : {},
			sources,
			theme,
			params: data.protocol === 2 ? parseParams(data.params) : {},
			selections: data.protocol === 2 ? parseSelections(data.selections) : {}
		};
	}
	/** Applies every token as a custom property on :root and records the colour mode. */
	function applyTheme(theme) {
		const root = document.documentElement;
		for (const [k, v] of Object.entries(theme.tokens)) root.style.setProperty(k, v);
		root.dataset.mode = theme.mode;
		root.style.colorScheme = theme.mode;
	}
	function post(msg) {
		window.parent.postMessage({
			mfw: 1,
			...msg
		}, "*");
	}
	function status(state, message) {
		post({
			type: "status",
			state,
			...message ? { message: message.slice(0, 200) } : {}
		});
	}
	/**
	* Asks the page to frame a provider's player over this widget at `rect`,
	* playing `video`. The runtime declares the provider under
	* `capabilities.players`; a widget frame has no origin, so the player
	* cannot run inside it. One player per widget: opening another replaces it.
	*/
	function openPlayer(provider, video, rect) {
		post({
			type: "player-open",
			provider,
			video,
			rect
		});
	}
	/** Places this widget's player at `rect` again. */
	function movePlayer(rect) {
		post({
			type: "player-move",
			rect
		});
	}
	/** Installs the one message listener and announces `ready`. */
	function startBridge(h) {
		window.addEventListener("message", (e) => {
			if (e.source !== window.parent) return;
			const d = e.data;
			if (!isObject(d) || d.mfw !== 1) return;
			try {
				if (d.type === "init") {
					const init = parseInit(d);
					if (init) h.onInit(init);
					else status("error", "the host sent a malformed init message");
				} else if (d.type === "theme") {
					const theme = parseTheme(d);
					if (theme) h.onTheme(theme);
				} else if (d.type === "param" && typeof d.name === "string" && paramValueOk(d.value)) h.onParam?.(d.name, d.value);
				else if (d.type === "selection" && typeof d.name === "string" && (selectionValueOk("keys", d.value) || selectionValueOk("interval", d.value))) h.onSelection?.(d.name, d.value);
				else if (d.type === "player" && (d.state === "open" || d.state === "closed" || d.state === "refused")) h.onPlayer?.(d.state);
				else if (d.type === "snapshot-request" && typeof d.requestId === "string") {
					const png = h.onSnapshot();
					if (png && png.length < 8388608) post({
						type: "snapshot",
						requestId: d.requestId,
						png
					});
				}
			} catch (err) {
				status("error", err instanceof Error ? err.message : "the widget failed");
			}
		});
		post({
			type: "ready",
			protocols: [...PROTOCOLS]
		});
	}
	// embed-runtime/src/youtube/main.ts
	(0, mkit_layout.plate)(document.body, { inset: false });
	var thumb = document.getElementById("thumb");
	var play = document.getElementById("play");
	var note = document.getElementById("msg");
	var ID = /^[A-Za-z0-9_-]{11}$/;
	var video = "";
	var url = null;
	var open = false;
	function fail(message) {
		play.hidden = true;
		note.hidden = false;
		note.textContent = message;
		status("error", message);
	}
	function whole() {
		const r = document.documentElement.getBoundingClientRect();
		return [
			0,
			0,
			r.width,
			r.height
		];
	}
	play.addEventListener("click", () => openPlayer("youtube", video, whole()));
	new ResizeObserver(() => {
		if (open) movePlayer(whole());
	}).observe(document.documentElement);
	function onPlayer(state) {
		open = state === "open";
		if (state === "refused") {
			note.hidden = false;
			note.textContent = "This video plays in the exported page.";
		}
	}
	function init(msg) {
		applyTheme(msg.theme);
		status("loading");
		const v = msg.options.video;
		if (typeof v !== "string" || !ID.test(v)) return fail("the youtube widget needs video=, the 11-character video id");
		video = v;
		play.setAttribute("aria-label", msg.alt ? `Play video: ${msg.alt}` : "Play video");
		const src = msg.sources.thumbnail;
		if (!src) return fail("the youtube widget has no thumbnail");
		if (url) URL.revokeObjectURL(url);
		url = URL.createObjectURL(new Blob([src.bytes], { type: src.mime || "image/png" }));
		thumb.onload = () => {
			play.hidden = false;
			status("loaded");
		};
		thumb.onerror = () => fail("the thumbnail failed to load");
		thumb.src = url;
	}
	/**
	* The thumbnail with its play mark, as a PNG data URL: at least 640 px
	* wide, the mark sized as on a 640 px figure.
	*/
	function snapshot() {
		if (!thumb.naturalWidth || !thumb.naturalHeight) return null;
		const c = document.createElement("canvas");
		c.width = Math.max(thumb.naturalWidth, 640);
		c.height = Math.round(c.width * thumb.naturalHeight / thumb.naturalWidth);
		const ctx = c.getContext("2d");
		if (!ctx) return null;
		ctx.drawImage(thumb, 0, 0, c.width, c.height);
		const s = c.width / 640;
		ctx.translate(c.width / 2 - 34 * s, c.height / 2 - 24 * s);
		ctx.scale(s, s);
		ctx.fillStyle = "rgba(0, 0, 0, 0.72)";
		ctx.beginPath();
		ctx.roundRect(0, 0, 68, 48, 12);
		ctx.fill();
		ctx.fillStyle = "#fff";
		ctx.beginPath();
		ctx.moveTo(27, 14);
		ctx.lineTo(27, 34);
		ctx.lineTo(45, 24);
		ctx.closePath();
		ctx.fill();
		try {
			return c.toDataURL("image/png");
		} catch {
			return null;
		}
	}
	startBridge({
		onInit: init,
		onTheme: applyTheme,
		onSnapshot: snapshot,
		onPlayer
	});
})(mkit.layout);
