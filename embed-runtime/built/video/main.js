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
	// embed-runtime/src/options.ts
	function flag(v) {
		if (typeof v === "boolean") return v;
		if (typeof v === "number") return v !== 0;
		return typeof v === "string" && /^(?:true|yes|on|1)$/i.test(v.trim());
	}
	// embed-runtime/src/video/core.ts
	var BY_EXTENSION = {
		mp4: "video/mp4",
		m4v: "video/mp4",
		webm: "video/webm",
		ogv: "video/ogg",
		ogg: "video/ogg",
		mov: "video/quicktime"
	};
	/** The media type to give the blob: the host's when it is a video type, else the file name's. */
	function videoMime(mime, name) {
		if (/^video\/[a-z0-9.+-]+$/i.test(mime)) return mime;
		return BY_EXTENSION[name.slice(name.lastIndexOf(".") + 1).toLowerCase()] ?? "video/mp4";
	}
	/** A readable reason for a MediaError code. */
	function mediaErrorMessage(code) {
		switch (code) {
			case 3: return "the video is damaged or cannot be decoded";
			case 4: return "this video format is not supported here";
			default: return "the video failed to load";
		}
	}
	/**
	* The moment `at=` asks for, in seconds, kept inside the media: from 0 to just
	* before its end (the last frame). Null when the option is absent or not a
	* time.
	*/
	function seekTarget(at, duration) {
		const t = typeof at === "number" ? at : typeof at === "string" && at.trim() ? Number(at) : NaN;
		if (!Number.isFinite(t) || t < 0) return null;
		if (!Number.isFinite(duration) || duration <= 0) return t;
		return Math.min(t, Math.max(0, duration - .001));
	}
	/**
	* Whether a drawn frame is blank: every sampled pixel transparent, or every
	* one the colour of the first (the fill under the frame, nothing drawn on
	* it). `rgba` is canvas image data.
	*/
	function isBlankFrame(rgba) {
		if (rgba.length < 4) return true;
		let clear = true;
		let flat = true;
		for (let i = 0; i + 3 < rgba.length; i += 4) {
			if (rgba[i + 3] !== 0) clear = false;
			if (rgba[i] !== rgba[0] || rgba[i + 1] !== rgba[1] || rgba[i + 2] !== rgba[2] || rgba[i + 3] !== rgba[3]) flat = false;
			if (!clear && !flat) return false;
		}
		return true;
	}
	// embed-runtime/src/video/main.ts
	(0, mkit_layout.plate)(document.body, { inset: false });
	var video = document.getElementById("v");
	var note = document.getElementById("msg");
	var url = null;
	var settled = false;
	var at;
	function fail(message) {
		settled = true;
		note.hidden = false;
		note.textContent = message;
		status("error", message);
	}
	function loaded() {
		if (settled) return;
		settled = true;
		note.hidden = true;
		status("loaded");
	}
	video.addEventListener("loadeddata", () => {
		const t = seekTarget(at, video.duration);
		if (t === null) return loaded();
		video.addEventListener("seeked", loaded, { once: true });
		video.currentTime = t;
	});
	video.addEventListener("error", () => fail(mediaErrorMessage(video.error?.code)));
	function init(msg) {
		applyTheme(msg.theme);
		video.setAttribute("aria-label", msg.alt);
		settled = false;
		status("loading");
		const src = msg.sources.video;
		if (!src) return fail("the video widget has no \"video\" source");
		if (url) URL.revokeObjectURL(url);
		video.loop = flag(msg.options.loop);
		video.muted = flag(msg.options.muted);
		at = msg.options.at;
		url = URL.createObjectURL(new Blob([src.bytes], { type: videoMime(src.mime, src.name) }));
		video.src = url;
		video.load();
	}
	/**
	* The frame on screen over the figure background, as a PNG data URL. A frame
	* that reads back blank is an error, never a poster (WebKitGTK's GL video
	* sink draws nothing and clears the fill).
	*/
	function snapshot() {
		if (!video.videoWidth || video.readyState < 2) return null;
		const c = document.createElement("canvas");
		c.width = video.videoWidth;
		c.height = video.videoHeight;
		const ctx = c.getContext("2d");
		if (!ctx) return null;
		ctx.fillStyle = getComputedStyle(document.body).backgroundColor;
		ctx.fillRect(0, 0, c.width, c.height);
		ctx.drawImage(video, 0, 0);
		let pixels;
		try {
			pixels = ctx.getImageData(0, 0, c.width, c.height).data;
		} catch {
			return null;
		}
		if (isBlankFrame(pixels)) throw new Error("the video frame came back blank");
		try {
			return c.toDataURL("image/png");
		} catch {
			return null;
		}
	}
	startBridge({
		onInit: init,
		onTheme: applyTheme,
		onSnapshot: snapshot
	});
})(mkit.layout);
